//! Debug: both clocks, network time and ways to set them.

mod sheet;
#[cfg(test)]
mod tests;
mod work;

use std::io;
use std::time::Instant;

use server::clock::{self, Reading, sntp};
use server::config::{Offer, zone_offer};
use server::state::Note;
use server::time::Zone;
use ui::Label;
use ui::model::{Bottom, ClockPage, Fact, Key, Menu, MenuRow, Opens, Place, Readings, Tone, Top};
use ui::screens::MENU_WINDOW;

use self::sheet::{Answer, Moment, Open, SheetKind};
use self::work::Work;
use super::pick::{self, Picked};
use crate::app::App;
use crate::language;
use crate::nav::{Control, Frame, Keys, Lane};
use crate::period::{CLOCKS_REFRESH, RETRY_PAUSE};

const CONTROLS: [Control; 2] =
    [Control::named(&[Key::A], Label::ControlChoose), Control::named(&[Key::B], Label::ControlBack)];

/// The page's rows, top to bottom.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Check,
    Zone,
    Offset,
    SetSystem,
    SetHardware,
    Sync,
}

impl Row {
    const ALL: [Row; 6] = [Row::Check, Row::Zone, Row::Offset, Row::SetSystem, Row::SetHardware, Row::Sync];

    fn at(index: usize) -> Row {
        Row::ALL[index.min(Row::ALL.len() - 1)]
    }

    fn label(self) -> Label {
        match self {
            Row::Check => Label::ClocksCheck,
            Row::Zone => Label::ClocksZone,
            Row::Offset => Label::ClocksOffset,
            Row::SetSystem => Label::ClocksSetSystem,
            Row::SetHardware => Label::ClocksSetHardware,
            Row::Sync => Label::ClocksSync,
        }
    }

    /// The prompt it opens.
    fn sheet(self) -> Option<SheetKind> {
        match self {
            Row::Offset => Some(SheetKind::Offset),
            Row::SetSystem => Some(SheetKind::System),
            Row::SetHardware => Some(SheetKind::Hardware),
            Row::Sync => Some(SheetKind::Sync),
            Row::Check | Row::Zone => None,
        }
    }
}

/// "2 s behind", "1:00:00 ahead" or "on time".
pub fn drift_text(network_minus_system: i64) -> String {
    let drift = clock::drift(network_minus_system);
    let (seconds, minutes) = if drift.is_behind {
        (Label::ClocksBehindSeconds, Label::ClocksBehind)
    } else {
        (Label::ClocksAheadSeconds, Label::ClocksAhead)
    };
    match drift.seconds {
        0 => language::string(Label::ClocksOnTime),
        n @ 1..60 => language::fill(seconds, &[&n.to_string()]),
        n => language::fill(minutes, &[&clock::hours_minutes_seconds(n)]),
    }
}

/// A reading and when it was taken.
#[derive(Clone, Copy)]
struct Sampled {
    reading: Reading,
    at: Instant,
}

pub struct Clocks {
    at: Place,
    /// The time zones, while open.
    pick: Option<Place>,
    /// UTC when the zones were listed; the list holds still.
    listed_at: u64,
    sheet: Option<Open>,
    sampled: Option<Sampled>,
    /// When the last clock read finished, ok or not.
    last_read: Option<Instant>,
    /// Backoff after thread exhaustion; clears on start or open.
    retry: Option<Instant>,
    /// A fresh read is due right after open or change.
    needs_read: bool,
    /// Bumped on open and change; drops stale in-flight reads.
    read_generation: u64,
    reading: Lane<(u64, io::Result<Sampled>)>,
    found: Option<work::Found>,
    /// The prompt to open once the running check ends.
    after_check: Option<SheetKind>,
    /// A failed reading is logged once.
    has_failed: bool,
    work: Work,
}

impl Clocks {
    pub fn new() -> Clocks {
        Clocks {
            at: Place::default(),
            pick: None,
            listed_at: 0,
            sheet: None,
            sampled: None,
            last_read: None,
            retry: None,
            needs_read: true,
            read_generation: 0,
            reading: Lane::default(),
            found: None,
            after_check: None,
            has_failed: false,
            work: Work::default(),
        }
    }

    /// Opens the page with fresh readings.
    pub fn open(&mut self) {
        self.pick = None;
        self.sheet = None;
        self.sampled = None;
        self.last_read = None;
        self.retry = None;
        self.needs_read = true;
        self.read_generation = self.read_generation.wrapping_add(1);
        self.after_check = None;
    }

    /// The clocks now, from the last reading.
    fn now(&self) -> Option<Reading> {
        self.sampled.map(|sampled| sampled.reading.after(sampled.at.elapsed().as_millis() as i64))
    }

    /// The zone set, or the one the first check found.
    fn zone(&self, frame: &Frame) -> Zone {
        frame.settings.zone.unwrap_or_else(|| self.default_zone())
    }

    /// The zone used while none is set: the checked one.
    fn default_zone(&self) -> Zone {
        self.found.map_or(Zone::Offset(0), |found| found.zone)
    }

    /// UTC seconds: network time if checked, else system time.
    fn utc(&self, frame: &Frame) -> u64 {
        let milliseconds = match self.found {
            Some(found) => found.sample.utc + found.sample.at.elapsed().as_millis() as i64,
            None => self.now().map_or_else(|| frame.app.plat.system_time(), |now| now.system),
        };
        clock::unix_seconds(milliseconds)
    }

    /// Every zone as of `listed_at`, the set and default marked.
    fn zones(&self, frame: &Frame) -> Offer<Zone> {
        zone_offer(frame.settings.zone, Some(self.default_zone()), self.listed_at)
    }

    /// Local network time now, once checked.
    fn network(&self, zone: Zone) -> Option<i64> {
        self.found.map(|found| clock::local(found.sample.utc + found.sample.at.elapsed().as_millis() as i64, zone))
    }

    /// Picks up finished readings and starts fresh ones off-thread.
    fn read(&mut self, app: &App) {
        if self.work.take_changed() {
            self.needs_read = true;
            self.retry = None;
            self.read_generation = self.read_generation.wrapping_add(1);
        }
        self.take_reading(app);
        let now = Instant::now();
        if self.retry.is_some_and(|at| at > now) {
            return;
        }
        let is_due = self.needs_read || self.last_read.is_none_or(|at| at.elapsed() >= CLOCKS_REFRESH);
        if !is_due || !self.reading.is_free() {
            return;
        }
        let plat = app.plat.clone();
        let generation = self.read_generation;
        let is_started = self.reading.start(app, move || {
            (generation, plat.read_clocks().map(|reading| Sampled { reading, at: Instant::now() }))
        });
        if is_started {
            self.needs_read = false;
            self.retry = None;
            self.take_reading(app);
        } else {
            self.retry = Some(now + RETRY_PAUSE);
        }
    }

    /// Applies a finished off-thread clock reading; logs failures once.
    fn take_reading(&mut self, app: &App) {
        let Some((generation, read)) = self.reading.take() else { return };
        if generation != self.read_generation {
            return;
        }
        self.last_read = Some(Instant::now());
        match read {
            Ok(sampled) => {
                self.sampled = Some(sampled);
                self.has_failed = false;
            }
            Err(error) if !self.has_failed => {
                self.has_failed = true;
                app.state.log(Note::clock_read_failed(&error));
            }
            Err(_) => {}
        }
    }

    /// Picks up a check's result; the first sets the zone.
    fn pick_up(&mut self, app: &App) {
        if let Some(found) = self.work.take_found() {
            self.found = Some(found);
            app.update_settings(|settings| {
                settings.zone.get_or_insert(found.zone);
            });
            if let Some(kind) = self.after_check.take() {
                self.sheet = self.sampled.map(|sampled| Open::new(kind, sampled.reading.offset));
            }
        } else if !self.work.is_checking() {
            self.after_check = None;
        }
    }

    pub fn prepare(&mut self, frame: &Frame) {
        self.read(frame.app);
        self.pick_up(frame.app);
    }

    /// Opens a prompt; one that needs network time checks first.
    fn ask(&mut self, app: &App, kind: SheetKind) {
        let Some(sampled) = self.sampled else { return };
        if kind.needs_network() && self.found.is_none() {
            self.after_check = Some(kind);
            self.work.check(app);
        } else {
            self.sheet = Some(Open::new(kind, sampled.reading.offset));
        }
    }

    /// Carries out an action against fresh readings off-thread.
    fn act(&mut self, frame: &Frame, action: clock::Action) {
        let network = self.found.map(|found| (found.sample, self.zone(frame)));
        if action.needs_network() && network.is_none() {
            return;
        }
        self.work.change(frame.app, action, network);
        self.sheet = None;
    }

    /// A and B of the page or its prompt.
    pub fn controls(&self) -> Vec<Control> {
        if self.pick.is_some() {
            return pick::CONTROLS.to_vec();
        }
        self.sheet.as_ref().map_or_else(|| CONTROLS.to_vec(), |_| Open::controls())
    }

    /// False when B leaves the page.
    pub fn input(&mut self, frame: &Frame, keys: &Keys) -> bool {
        if let Some(open) = self.sheet.as_mut() {
            match open.input(keys) {
                Answer::Stay => {}
                Answer::Close => self.sheet = None,
                Answer::Act(action) => self.act(frame, action),
            }
            return true;
        }
        if let Some(place) = self.pick {
            self.pick_input(frame, keys, place);
            return true;
        }
        if keys.is_pressed(Key::B) {
            return false;
        }
        let total = Row::ALL.len();
        self.at.step(keys.up_down, total, MENU_WINDOW);
        self.at.scroll(keys.scroll, total, MENU_WINDOW);
        let mut is_chosen = keys.is_pressed(Key::A);
        if keys.row.is_some_and(|i| self.at.tap(i, total, MENU_WINDOW)) {
            is_chosen = true;
        }
        let row = Row::at(self.at.cursor());
        match row {
            Row::Zone if is_chosen => {
                self.listed_at = self.utc(frame);
                let zones = self.zones(frame);
                self.pick = Some(pick::open(zones.opening(), zones.values.len()));
            }
            Row::Check if is_chosen => self.work.check(frame.app),
            _ if is_chosen => row.sheet().into_iter().for_each(|kind| self.ask(frame.app, kind)),
            _ => {}
        }
        true
    }

    /// Moves through the zones; A or a tap stores one.
    fn pick_input(&mut self, frame: &Frame, keys: &Keys, mut place: Place) {
        let zones = self.zones(frame);
        self.pick = match pick::input(&mut place, keys, zones.values.len()) {
            Picked::Stay => Some(place),
            Picked::Close => None,
            Picked::Chosen(i) => {
                if let Some(zone) = zones.values.get(i) {
                    frame.app.update_settings(|settings| settings.zone = Some(*zone));
                }
                None
            }
        };
    }

    #[inline(never)]
    pub fn top(&self, frame: &Frame) -> Top {
        let (date, time) = (frame.settings.date, frame.settings.time);
        let moment = |milliseconds: i64| clock::moment(milliseconds, date, time, language::current());
        let fact =
            |label: Label, value: String, tone: Tone| Fact { label: language::string(label), value, tone, mark: None };
        let unknown = |label: Label| fact(label, language::UNKNOWN.into(), Tone::Muted);
        let now = self.now();
        let system = now.map_or_else(|| frame.app.plat.system_time(), |now| now.system);
        let clocks = match now {
            Some(now) => {
                let tone = if clock::is_zero(now.offset) { Tone::Plain } else { Tone::Warn };
                [
                    fact(Label::FactHardwareClock, moment(now.hardware), Tone::Plain),
                    fact(Label::FactUserOffset, clock::offset_text(now.offset), tone),
                ]
            }
            None => [unknown(Label::FactHardwareClock), unknown(Label::FactUserOffset)],
        };
        let network = match (self.network(self.zone(frame)), self.found) {
            (Some(network), Some(found)) => {
                let checked = clock::time_of_day(found.system, time, language::current());
                [
                    fact(Label::FactNetworkTime, moment(network), Tone::Good),
                    fact(Label::FactSystemTimeIs, drift_text(network - system), Tone::Plain),
                    fact(
                        Label::FactChecked,
                        language::fill(Label::ClocksCheckedAt, &[&checked, sntp::HOST]),
                        Tone::Plain,
                    ),
                ]
            }
            _ => [
                unknown(Label::FactNetworkTime),
                unknown(Label::FactSystemTimeIs),
                fact(Label::FactChecked, language::string(Label::ValueNever), Tone::Muted),
            ],
        };
        let first = fact(Label::FactSystemTime, moment(system), Tone::Plain);
        let rows = std::iter::once(first).chain(clocks).chain(network).collect();
        Top::Readings(Readings { title: language::string(Label::HeadClocks), rows })
    }

    #[inline(never)]
    pub fn bottom(&self, frame: &Frame) -> Bottom {
        let say = |zone, utc| clock::zone_name(zone, utc, language::current());
        let row = |i: usize| {
            let row = Row::ALL[i];
            let (value, tone) = match row {
                Row::Check if self.work.is_checking() => (language::string(Label::ClocksChecking), Tone::Muted),
                Row::Check => (sntp::HOST.to_string(), Tone::Muted),
                Row::Zone => {
                    let utc = self.utc(frame);
                    (frame.settings.zone.map_or_else(|| language::UNKNOWN.into(), |zone| say(zone, utc)), Tone::Accent)
                }
                _ => (String::new(), Tone::Muted),
            };
            let opens = match row {
                Row::Zone => Opens::List,
                _ if row.sheet().is_some() => Opens::Page,
                _ => Opens::Nothing,
            };
            MenuRow { name: language::string(row.label()), value, note: String::new(), tone, opens, is_enabled: true }
        };
        let total = Row::ALL.len();
        let rows = self.at.list(total, MENU_WINDOW, row);
        let moment = self.now().map(|now| Moment {
            now,
            network: self.network(self.zone(frame)),
            time_format: frame.settings.time,
        });
        let sheet = self.sheet.as_ref().zip(moment).and_then(|(open, at)| open.sheet(&at));
        let picker = self.pick.map(|place| {
            pick::picker(language::string(Label::ClocksZone), &self.zones(frame), place, |zone| {
                say(*zone, self.listed_at)
            })
        });
        let menu = Menu {
            title: language::string(Label::HeadClocks),
            note: String::new(),
            has_back: true,
            rows,
            shift: self.at.shift(total, MENU_WINDOW),
            actions: Vec::new(),
            header: None,
            picker,
        };
        Bottom::Clocks(ClockPage { menu, sheet })
    }
}
