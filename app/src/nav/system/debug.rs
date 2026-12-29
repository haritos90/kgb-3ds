//! The Debug page of the System tab: pacing and counters.

use std::sync::atomic::Ordering;

use server::config::Offer;
use server::platform::{Io, MEASURED_IO};
use server::state::Kind as JobKind;
use ui::Label;
use ui::model::{Bottom, DebugInfo, Key, Menu, MenuRow, Opens, Pair, Picker, Place, Speed, Tone, Top};
use ui::screens::MENU_WINDOW;

use super::pick::{self, Picked};
use super::{Page, State, test_crash};
use crate::language;
use crate::nav::{Control, Effect, Frame, Keys, diag};

/// Read and write sizes a call may take.
const CALL_SIZES_KIB: [u32; 6] = [4, 8, 16, 32, 64, 128];
/// Socket buffer sizes; zero leaves the system's.
const SOCKET_BYTES: [u32; 5] = [0, 0x4000, 0x8000, 0xC000, 0xFFFF];
/// Pauses after a read or a write.
const PAUSES_MS: [u32; 8] = [0, 1, 2, 4, 8, 12, 16, 20];
const BYTES_PER_KIB: u32 = 1024;
const BYTES_PER_MIB: f64 = 1_048_576.0;
/// Decimals a speed in megabytes a second shows.
const SPEED_PLACES: usize = 1;

/// A size in kibibytes, rounded.
fn kib_text(bytes: usize) -> String {
    language::fill(Label::UnitKib, &[&((bytes as u32 + BYTES_PER_KIB / 2) / BYTES_PER_KIB).to_string()])
}

fn ms_text(milliseconds: u32) -> String {
    language::fill(Label::UnitMs, &[&milliseconds.to_string()])
}

/// A pacing value the page can change.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DebugRow {
    ReadSize,
    WriteSize,
    ReadPause,
    WritePause,
    SocketBuffer,
}

impl DebugRow {
    /// In the order of the rows.
    const ALL: [DebugRow; 5] =
        [DebugRow::ReadSize, DebugRow::WriteSize, DebugRow::ReadPause, DebugRow::WritePause, DebugRow::SocketBuffer];

    /// The row at `index`; the last one beyond the end.
    fn at(index: usize) -> DebugRow {
        DebugRow::ALL[index.min(DebugRow::ALL.len() - 1)]
    }

    fn name(self) -> String {
        language::string(match self {
            DebugRow::ReadSize => Label::DebugReadSize,
            DebugRow::WriteSize => Label::DebugWriteSize,
            DebugRow::ReadPause => Label::DebugReadPause,
            DebugRow::WritePause => Label::DebugWritePause,
            DebugRow::SocketBuffer => Label::DebugSocketBuffer,
        })
    }

    /// The value in use: bytes, or milliseconds for a pause.
    fn current(self, io: &Io) -> u32 {
        match self {
            DebugRow::ReadSize => io.read_max as u32,
            DebugRow::WriteSize => io.write_max as u32,
            DebugRow::ReadPause => io.read_pause_ms,
            DebugRow::WritePause => io.write_pause_ms,
            DebugRow::SocketBuffer => io.socket,
        }
    }

    /// The default value.
    fn measured(self) -> u32 {
        self.current(&MEASURED_IO)
    }

    /// Every value offered, with the used and default ones.
    fn offer(self, io: &Io) -> Offer<u32> {
        let offered: Vec<u32> = match self {
            DebugRow::ReadSize | DebugRow::WriteSize => CALL_SIZES_KIB.iter().map(|n| n * BYTES_PER_KIB).collect(),
            DebugRow::ReadPause | DebugRow::WritePause => PAUSES_MS.to_vec(),
            DebugRow::SocketBuffer => SOCKET_BYTES.to_vec(),
        };
        Offer::sorted(&offered, Some(self.current(io)), Some(self.measured()))
    }

    fn text(self, value: u32) -> String {
        match self {
            DebugRow::ReadPause | DebugRow::WritePause => ms_text(value),
            DebugRow::SocketBuffer if value == 0 => language::string(Label::DebugSystem),
            _ => kib_text(value as usize),
        }
    }

    /// `io` with `value` in this row, chosen by hand.
    fn chosen(self, io: Io, value: u32, kept: &Io) -> Io {
        match self {
            DebugRow::ReadSize => Io { read_max: value as usize, ..io },
            DebugRow::WriteSize => Io { write_max: value as usize, ..io },
            DebugRow::ReadPause => Io { read_pause_ms: value, ..io },
            DebugRow::WritePause => Io { write_pause_ms: value, ..io },
            DebugRow::SocketBuffer if value == io.socket => io,
            DebugRow::SocketBuffer => Io { socket: value, ..io }.by_choice(kept),
        }
    }

    /// Its values as a list over the page.
    fn picker(self, io: &Io, place: Place) -> Picker {
        pick::picker(self.name(), &self.offer(io), place, |value| self.text(*value))
    }
}

/// What a row of the page holds.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    Diag(usize),
    Clocks,
    Screenshot,
    TestCrash,
    /// The Pacing label; no cursor rests on it.
    Heading,
    Pacing(DebugRow),
}

/// The Pacing label's row, below the pages and actions.
const HEADING: usize = diag::ROWS.len() + 3;
/// Every row, the pacing values last.
const TOTAL: usize = HEADING + 1 + DebugRow::ALL.len();
/// The rows the cursor steps past.
pub(super) const HEADINGS: [usize; 1] = [HEADING];

/// The pacing value at `row`; the last beyond the end.
fn pacing(row: usize) -> DebugRow {
    DebugRow::at(row.saturating_sub(HEADING + 1))
}

fn line(row: usize) -> Line {
    match row.checked_sub(diag::ROWS.len()) {
        None => Line::Diag(row),
        Some(0) => Line::Clocks,
        Some(1) => Line::Screenshot,
        Some(2) => Line::TestCrash,
        Some(_) if row == HEADING => Line::Heading,
        Some(_) => Line::Pacing(pacing(row)),
    }
}

/// Speeds now, buffer sizes and socket counters.
#[inline(never)]
pub(super) fn top(frame: &Frame) -> Top {
    use server::http::{READ_WAITS, READS, WRITE_WAITS, WRITES};
    // From 0.0: an empty float sum would print as -0.0.
    let speed = |is_counted: fn(JobKind) -> bool| {
        frame.app.state.with_transfers(|list| {
            let counted = list.iter().filter(|transfer| is_counted(transfer.job().kind));
            counted.fold(0.0, |total, transfer| total + frame.rates.get(transfer.id()))
        })
    };
    let up = speed(|kind| matches!(kind, JobKind::Upload | JobKind::Replace | JobKind::Install));
    let down = speed(|kind| kind == JobKind::Download);
    let mbs = |value: f64| language::decimal(value / BYTES_PER_MIB, SPEED_PLACES);
    let (rcv, snd) = frame.app.plat.socket_buffers().unwrap_or((0, 0));
    let count = |counter: &std::sync::atomic::AtomicU32| language::count(u64::from(counter.load(Ordering::Relaxed)));
    let info = DebugInfo {
        tests: vec![
            Speed {
                label: language::string(Label::KindUpload),
                value: mbs(up),
                unit: language::string(Label::DebugUnitMbps),
            },
            Speed {
                label: language::string(Label::KindDownload),
                value: mbs(down),
                unit: language::string(Label::DebugUnitMbps),
            },
        ],
        note: language::string(Label::DebugNow),
        facts: vec![
            Pair::new(language::string(Label::DebugReceiveBuffer), kib_text(rcv as usize)),
            Pair::new(language::string(Label::DebugSendBuffer), kib_text(snd as usize)),
            Pair::new(language::string(Label::DebugReads), count(&READS)),
            Pair::new(language::string(Label::DebugReadWaits), count(&READ_WAITS)),
            Pair::new(language::string(Label::DebugWrites), count(&WRITES)),
            Pair::new(language::string(Label::DebugWriteWaits), count(&WRITE_WAITS)),
        ],
    };
    Top::Debug(info)
}

impl State {
    pub(super) fn debug_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        if let Some(place) = self.debug_pick {
            return self.debug_pick_input(frame, keys, place);
        }
        self.debug.step(keys.up_down, TOTAL, MENU_WINDOW);
        self.debug.scroll(keys.scroll, TOTAL, MENU_WINDOW);
        let mut is_chosen = keys.is_pressed(Key::A);
        if keys.row.is_some_and(|i| self.debug.tap(i, TOTAL, MENU_WINDOW)) {
            is_chosen = true;
        }
        if keys.is_pressed(Key::B) {
            self.page = Page::Menu;
            return Effect::None;
        }
        if !is_chosen {
            return Effect::None;
        }
        match line(self.debug.cursor()) {
            Line::Diag(page) => {
                self.diag.open(page);
                self.page = Page::Diag;
            }
            Line::Clocks => {
                self.clocks.open();
                self.page = Page::Clocks;
            }
            Line::Screenshot => return Effect::Screenshot,
            Line::TestCrash => return Effect::Ask(test_crash::ask(frame.app)),
            Line::Pacing(row) => {
                let offer = row.offer(&frame.app.io());
                self.debug_pick = Some(pick::open(offer.opening(), offer.values.len()));
            }
            Line::Heading => {}
        }
        Effect::None
    }

    /// Up and Down move, A or a tap picks.
    fn debug_pick_input(&mut self, frame: &Frame, keys: &Keys, mut place: Place) -> Effect {
        let row = pacing(self.debug.cursor());
        let io = frame.app.io();
        let offer = row.offer(&io);
        self.debug_pick = match pick::input(&mut place, keys, offer.values.len()) {
            Picked::Stay => Some(place),
            Picked::Close => None,
            Picked::Chosen(i) => {
                if let Some(value) = offer.values.get(i) {
                    let picked = row.chosen(io, *value, &frame.app.state.settings().io);
                    frame.app.plat.set_io(picked.still_asking(&frame.app.plat.io()));
                }
                None
            }
        };
        Effect::None
    }

    pub(super) fn debug_controls(&self) -> Vec<Control> {
        if self.debug_pick.is_some() {
            return pick::CONTROLS.to_vec();
        }
        let act = match line(self.debug.cursor()) {
            Line::Diag(_) | Line::Clocks => Label::ControlOpen,
            Line::Screenshot => Label::ControlSave,
            Line::TestCrash | Line::Pacing(_) | Line::Heading => Label::ControlChoose,
        };
        vec![Control::named(&[Key::A], act), Control::named(&[Key::B], Label::ControlBack)]
    }

    #[inline(never)]
    pub(super) fn debug_bottom(&self, frame: &Frame) -> Bottom {
        let io = frame.app.io();
        let row = |name: String, value: String, tone: Tone, opens: Opens| MenuRow {
            name,
            value,
            note: String::new(),
            tone,
            opens,
            is_enabled: true,
        };
        let page = |label: Label| row(language::string(label), String::new(), Tone::Muted, Opens::Page);
        let action = |label: Label| row(language::string(label), String::new(), Tone::Muted, Opens::Nothing);
        let rows = self.debug.list(TOTAL, MENU_WINDOW, |i| match line(i) {
            Line::Diag(at) => page(diag::ROWS[at]),
            Line::Clocks => page(Label::DebugRowClocks),
            Line::Screenshot => action(Label::DebugRowScreenshot),
            Line::TestCrash => action(Label::DebugRowTestCrash),
            Line::Heading => {
                MenuRow::heading(language::string(Label::DebugPacing), language::string(Label::DebugResets))
            }
            Line::Pacing(pacing) => row(pacing.name(), pacing.text(pacing.current(&io)), Tone::Accent, Opens::List),
        });
        let pacing = pacing(self.debug.cursor());
        Bottom::Menu(Menu {
            title: language::string(Label::HeadDebug),
            note: String::new(),
            has_back: true,
            rows,
            shift: self.debug.shift(TOTAL, MENU_WINDOW),
            actions: Vec::new(),
            header: None,
            picker: self.debug_pick.map(|place| pacing.picker(&io, place)),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use server::host::HostSystem;
    use server::net::Server;
    use server::platform::Pacing;
    use server::time::Formats;

    use super::*;
    use crate::buttons::Buttons;
    use crate::tests::{Bench, answered};

    #[test]
    fn another_buffer_size_chosen_on_the_page_ends_a_fallback() {
        let kept = Io { read_pause_ms: 8, ..MEASURED_IO };
        let plain = Io { socket: 0, receive_buffer: 0, send_buffer: 0, ..MEASURED_IO };
        let fallback = Io { read_pause_ms: 0, is_fallback: true, ..plain };
        let chosen = DebugRow::SocketBuffer.chosen(fallback, 0x4000, &kept);
        assert_eq!(chosen, Io { socket: 0x4000, read_pause_ms: 8, ..plain });
        assert_eq!(DebugRow::SocketBuffer.chosen(fallback, 0, &kept), fallback, "the size in use is no choice");
        assert_eq!(DebugRow::ReadPause.chosen(fallback, 4, &kept), Io { read_pause_ms: 4, ..fallback });
        let tried = Io { read_pause_ms: 4, ..MEASURED_IO };
        assert_eq!(DebugRow::SocketBuffer.chosen(tried, 0x4000, &kept), Io { socket: 0x4000, ..tried });
    }

    #[test]
    fn a_value_picked_on_a_refused_listener_leaves_its_sizes_asked_for() {
        let mut bench = Bench::new("debug-refused-listener", Some(&answered()));
        let mut system = HostSystem::default();
        system.fail_sizes = true.into();
        system.set_io(MEASURED_IO);
        let installer = bench.app.installer().unwrap();
        let app = &mut bench.app;
        let server = Server::start(Arc::new(system), app.storages.clone(), app.state.clone(), installer, 0);
        app.server = Some(server.unwrap());
        app.plat.set_io(MEASURED_IO);
        // The listener asked for these sizes already.
        app.plat.take_relisten();
        let mut page = State::new(Formats::default());
        let offer = DebugRow::ReadPause.offer(&bench.app.io());
        let slower = offer.values.iter().position(|pause| *pause == 8).unwrap();
        page.debug = Place::at(HEADING + 3, TOTAL, MENU_WINDOW);
        page.debug_pick = Some(pick::open(slower, offer.values.len()));
        let (pressed, none) = (Buttons::from(Key::A), Buttons::empty());
        page.debug_input(&Frame::new(&bench.app, &bench.view), &Keys::new(pressed, pressed, pressed, (none, 0), None));
        assert_eq!(bench.app.io(), Io { read_pause_ms: 8, ..MEASURED_IO.plain() });
        assert_eq!(bench.app.plat.io().buffers(), MEASURED_IO.buffers());
    }
}
