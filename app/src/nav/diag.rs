//! Debug pages: a monitor, console facts, button and font tests.

mod monitor;
mod motion;
#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Instant;

use ui::Label;
use ui::model::{Bottom, Command, Facts, Key, List, Menu, MenuRow, Opens, Pad, Pair, Place, Tone, Top, Touch};
use ui::screens::MENU_WINDOW;

use super::lane::Lane;
use super::{Control, Frame, Keys};
use crate::buttons::Buttons;
use crate::language;
use crate::meter::{self, Meter};
use crate::period::DIAG_REFRESH;
use crate::platform::{Fact, Fixed, Known, PadReading, Section, Slow};

/// The rows this adds to the Debug menu.
pub const ROWS: [Label; 4] =
    [Label::DebugRowMonitor, Label::DebugRowDiagnostics, Label::DebugRowButtonTest, Label::DebugRowFontTest];

/// What an opened row shows.
#[derive(Default, PartialEq)]
enum Mode {
    Monitor,
    #[default]
    Facts,
    Test,
    Font,
}

/// A page of facts as it was last read.
struct Page {
    generation: u32,
    section: usize,
    has_ids: bool,
    slow_version: u32,
    read_at: Instant,
    facts: Facts,
}

#[derive(Default)]
pub struct Diag {
    mode: Mode,
    at: Place,
    /// Where the Monitor's list stands.
    monitor_at: Place,
    shows_ids: bool,
    pad: Pad,
    sensors: motion::Sensors,
    fixed: Option<Arc<Fixed>>,
    unread_fixed: Option<Fixed>,
    fixed_lane: Lane<Fixed>,
    page: Option<Page>,
    facts_lane: Lane<Page>,
    /// Increments each open; discards stale reads.
    generation: u32,
    slow: Option<Arc<Slow>>,
    /// Moves each time slow readings arrive.
    slow_version: u32,
    /// Title stamp of the slow readings; none asks again.
    slow_stamp: Option<u32>,
    slow_lane: Lane<Slow>,
}

/// Non-identifying placeholder rows for live, storage and misc sections.
fn live_rows(section: Section) -> &'static [Label] {
    match section {
        Section::Battery => &[
            Label::DiagLevel,
            Label::DiagCharging,
            Label::DiagVoltage,
            Label::DiagTemperature,
            Label::DiagUseRate,
            Label::DiagAdapter,
            Label::DiagMcuFirmware,
            Label::DiagPmicVendor,
            Label::DiagBatteryVendor,
        ],
        Section::Hardware => &[
            Label::DiagUpperScreen,
            Label::DiagLowerScreen,
            Label::DiagHeadphones,
            Label::DiagGameCard,
            Label::DiagSdCard,
            Label::DiagSoundOutput,
            Label::DiagBrightness,
            Label::DiagPowerSaving,
            Label::Diag3dSlider,
            Label::DiagVolume,
        ],
        Section::Storage => &[Label::DiagSdCluster],
        Section::Misc => {
            &[Label::DiagManufactured, Label::DiagTitles, Label::DiagTickets, Label::DiagWiFiSignal, Label::DiagAddress]
        }
        Section::Kernel | Section::System => &[],
    }
}

/// Formats `facts` into display pairs, hiding identifiers until asked.
fn shown_pairs(facts: &[Fact], shows_ids: bool) -> Vec<Pair> {
    let shown = |fact: &Fact| {
        if fact.is_identifier && !shows_ids { language::string(Label::DiagHidden) } else { fact.value.clone() }
    };
    facts.iter().map(|fact| Pair::new(language::string(fact.label), shown(fact))).collect()
}

/// Dashes for a section while its readings run off-thread.
fn placeholder(section: Section, shows_ids: bool, fixed: Option<&Fixed>, slow: Option<&Slow>) -> Facts {
    let rows = match (section, fixed) {
        (Section::Kernel, Some(fixed)) => shown_pairs(&fixed.kernel, shows_ids),
        (Section::System, Some(fixed)) => shown_pairs(&fixed.system, shows_ids),
        _ => live_rows(section).iter().map(|&label| Pair::new(language::string(label), language::UNKNOWN)).collect(),
    };
    let table = (section == Section::Storage).then(|| slow.map(|slow| slow.storage.clone())).flatten();
    Facts { title: language::string(section.label()), rows, table }
}

/// Moves the cursor by D-pad, drag and tap, in view.
fn follow(at: &mut Place, keys: &Keys, total: usize) {
    at.step(keys.up_down, total, MENU_WINDOW);
    at.scroll(keys.scroll, total, MENU_WINDOW);
    if let Some(i) = keys.row {
        at.tap(i, total, MENU_WINDOW);
    }
}

impl Diag {
    /// Opens one of `ROWS`.
    pub fn open(&mut self, row: usize) {
        self.mode = match row {
            0 => Mode::Monitor,
            1 => Mode::Facts,
            2 => Mode::Test,
            _ => Mode::Font,
        };
        self.monitor_at = Place::default();
        self.pad = Pad::default();
        self.sensors = motion::Sensors::default();
        self.generation = self.generation.wrapping_add(1);
        self.page = None;
        self.slow_stamp = None;
    }

    pub fn is_testing(&self) -> bool {
        self.mode == Mode::Test
    }

    /// Whether the facts page shows, or still holds, identifiers.
    pub fn shows_ids(&self) -> bool {
        self.mode == Mode::Facts && (self.shows_ids || self.page.as_ref().is_some_and(|page| page.has_ids))
    }

    pub fn is_monitoring(&self) -> bool {
        self.mode == Mode::Monitor
    }

    pub fn stop(&mut self) {
        self.mode = Mode::Facts;
    }

    /// Takes a reading; false when L+R or Exit ends it.
    pub fn sample(&mut self, pad_reading: &PadReading, touch: Option<Touch>) -> bool {
        let is_exit = pad_reading.held.has_chord(pad_reading.down, Buttons::L_AND_R);
        if is_exit || touch == Some(Touch::Key(Key::B)) {
            self.stop();
            return false;
        }
        self.pad = Pad {
            held: pad_reading.held.bits(),
            is_home_held: pad_reading.is_home_held,
            circle: pad_reading.circle,
            stick: pad_reading.stick,
            touch: pad_reading.touch,
            slider: pad_reading.slider,
            volume: pad_reading.volume,
            motion: self.sensors.follow(&pad_reading.motion),
        };
        true
    }

    /// The open page's keys; false when B leaves it.
    pub fn input(&mut self, keys: &Keys) -> bool {
        match self.mode {
            Mode::Font => return !keys.is_pressed(Key::B),
            Mode::Monitor => {
                follow(&mut self.monitor_at, keys, monitor::ROWS);
                return !keys.is_pressed(Key::B);
            }
            Mode::Facts | Mode::Test => {}
        }
        let was = self.at.cursor();
        follow(&mut self.at, keys, Section::ALL.len());
        if self.at.cursor() != was {
            self.page = None;
        }
        if keys.is_pressed(Key::X) {
            self.shows_ids = !self.shows_ids;
            self.page = None;
        }
        !keys.is_pressed(Key::B)
    }

    /// Reads fixed, slow and live facts off the screen thread.
    pub fn prepare(&mut self, frame: &Frame) {
        if self.mode != Mode::Facts {
            return;
        }
        let at = self.at.cursor().min(Section::ALL.len() - 1);
        let ids = self.shows_ids;
        self.read_fixed(frame);
        self.read_slow(frame);
        self.read_facts(frame, at, ids);
    }

    /// Loads one-time console facts once, off the screen thread.
    fn read_fixed(&mut self, frame: &Frame) {
        if self.unread_fixed.is_none() && self.fixed.is_none() {
            self.unread_fixed = Some(frame.app.plat.unread_fixed());
        }
        if let Some(fixed) = self.fixed_lane.take() {
            self.fixed = Some(Arc::new(fixed));
            self.unread_fixed = None;
        }
        if self.fixed.is_some() || !self.fixed_lane.is_free() {
            return;
        }
        let plat = frame.app.plat.clone();
        self.fixed_lane.start(frame.app, move || plat.fixed());
        if let Some(fixed) = self.fixed_lane.take() {
            self.fixed = Some(Arc::new(fixed));
            self.unread_fixed = None;
        }
    }

    /// Starts stale slow readings; takes finished ones.
    fn read_slow(&mut self, frame: &Frame) {
        if self.slow.is_none() {
            self.slow = Some(Arc::new(frame.app.plat.unread_slow()));
        }
        if let Some(slow) = self.slow_lane.take() {
            self.slow = Some(Arc::new(slow));
            self.slow_version = self.slow_version.wrapping_add(1);
        }
        let stamp = frame.app.plat.titles_turn();
        if self.slow_stamp == Some(stamp) || !self.slow_lane.is_free() {
            return;
        }
        let plat = frame.app.plat.clone();
        if self.slow_lane.start(frame.app, move || plat.read_slow()) {
            self.slow_stamp = Some(stamp);
        }
        if let Some(slow) = self.slow_lane.take() {
            self.slow = Some(Arc::new(slow));
            self.slow_version = self.slow_version.wrapping_add(1);
        }
    }

    /// Reads the open section off-thread when missing or stale.
    fn read_facts(&mut self, frame: &Frame, at: usize, ids: bool) {
        if self.page.as_ref().is_some_and(|page| page.section != at || page.has_ids != ids) {
            self.page = None;
        }
        self.take_facts(frame.now, at, ids);
        let Some(fixed) = self.fixed.clone() else { return };
        let is_old = |page: &Page| {
            Section::ALL[at].is_live() && frame.now.saturating_duration_since(page.read_at) >= DIAG_REFRESH
        };
        let is_stale = |page: &Page| page.slow_version != self.slow_version || is_old(page);
        if self.page.as_ref().is_none_or(is_stale) && self.facts_lane.is_free() {
            let slow = self.slow.get_or_insert_with(|| Arc::new(frame.app.plat.unread_slow())).clone();
            let plat = frame.app.plat.clone();
            let (section, generation, slow_version, read_at) =
                (Section::ALL[at], self.generation, self.slow_version, frame.now);
            let ip = frame.status.ip.clone();
            let use_rate = meter::use_rate(frame.app.state.use_rate());
            self.facts_lane.start(frame.app, move || {
                let known = Known { ip: &ip, use_rate: &use_rate };
                let facts = plat.facts(&fixed, &slow, section, ids, &known);
                Page { generation, section: at, has_ids: ids, slow_version, read_at, facts }
            });
            self.take_facts(frame.now, at, ids);
        }
    }

    fn take_facts(&mut self, now: Instant, at: usize, ids: bool) {
        if let Some(mut page) = self.facts_lane.take()
            && page.generation == self.generation
            && page.section == at
            && page.has_ids == ids
        {
            page.read_at = now;
            self.page = Some(page);
        }
    }

    pub fn controls(&self) -> Vec<Control> {
        match self.mode {
            Mode::Test => Vec::new(),
            Mode::Monitor | Mode::Font => vec![Control::named(&[Key::B], Label::ControlBack)],
            Mode::Facts => {
                vec![Control::named(&[Key::X], self.ids_label()), Control::named(&[Key::B], Label::ControlBack)]
            }
        }
    }

    #[inline(never)]
    pub fn top(&self, frame: &Frame, meter: &Meter) -> Top {
        match self.mode {
            Mode::Test => return Top::Pad(self.pad.clone()),
            Mode::Monitor => return Top::Monitor(monitor::top(meter, frame.status)),
            Mode::Font => return Top::FontTest,
            Mode::Facts => {}
        }
        let at = self.at.cursor().min(Section::ALL.len() - 1);
        let fixed = self.fixed.as_deref().or(self.unread_fixed.as_ref());
        let empty = || placeholder(Section::ALL[at], self.shows_ids, fixed, self.slow.as_deref());
        Top::Facts(self.page.as_ref().map_or_else(empty, |page| page.facts.clone()))
    }

    #[inline(never)]
    pub fn bottom(&self, frame: &Frame, meter: &Meter) -> Bottom {
        match self.mode {
            Mode::Test => return Bottom::Pad(self.pad.clone()),
            Mode::Monitor => {
                let rows = monitor::rows(meter, frame.app, frame.status);
                return Bottom::Menu(Menu {
                    title: language::string(Label::HeadMonitor),
                    note: String::new(),
                    has_back: true,
                    rows: self.monitor_at.list(rows.len(), MENU_WINDOW, |i| rows[i].clone()),
                    shift: self.monitor_at.shift(rows.len(), MENU_WINDOW),
                    actions: Vec::new(),
                    header: None,
                    picker: None,
                });
            }
            Mode::Font => {
                return Bottom::Menu(Menu {
                    title: language::string(Label::HeadFontTest),
                    note: String::new(),
                    has_back: true,
                    rows: List { total: 0, rows: Vec::new(), cursor: None, first: 0 },
                    shift: 0,
                    actions: Vec::new(),
                    header: None,
                    picker: None,
                });
            }
            Mode::Facts => {}
        }
        let row = |i: usize| MenuRow {
            name: language::string(Section::ALL[i].label()),
            value: String::new(),
            note: String::new(),
            tone: Tone::Muted,
            opens: Opens::Nothing,
            is_enabled: true,
        };
        Bottom::Menu(Menu {
            title: language::string(Label::HeadDiagnostics),
            note: String::new(),
            has_back: true,
            rows: self.at.list(Section::ALL.len(), MENU_WINDOW, row),
            shift: self.at.shift(Section::ALL.len(), MENU_WINDOW),
            actions: Vec::new(),
            header: Some(Command::new(Key::X, language::string(self.ids_label()))),
            picker: None,
        })
    }

    fn ids_label(&self) -> Label {
        if self.shows_ids { Label::ControlHideIds } else { Label::ControlShowIds }
    }
}
