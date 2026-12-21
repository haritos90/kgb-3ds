//! What the loop samples for the screens.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use server::message::{Kind, Level};
use server::net::Server;
use server::platform::Space;
use server::state::{Line, State, Transfer};
use server::toast;
use ui::model::{LogLine, Tone};

use crate::app::App;
use crate::language;
use crate::nav::Lane;
use crate::note::Note;
use crate::period::{RATE_SMOOTHING, RATE_STEP};
use crate::platform::{Battery, Platform, installed_ram};

const LOG_LINES: usize = 16;

struct Rate {
    done: u64,
    at: Instant,
    smoothed: f64,
}

#[derive(Default)]
pub struct Rates(HashMap<u32, Rate>);

impl Rates {
    pub fn update(&mut self, list: &[Arc<Transfer>]) {
        let now = Instant::now();
        self.0.retain(|id, _| list.iter().any(|transfer| transfer.id() == *id));
        for transfer in list {
            let done = transfer.done();
            let rate = self.0.entry(transfer.id()).or_insert(Rate { done, at: transfer.started(), smoothed: 0.0 });
            let elapsed = now.duration_since(rate.at).as_secs_f64();
            if elapsed >= RATE_STEP.as_secs_f64() {
                let inst = done.saturating_sub(rate.done) as f64 / elapsed;
                let blend = (elapsed / RATE_SMOOTHING.as_secs_f64()).min(1.0);
                rate.smoothed =
                    if rate.smoothed == 0.0 { inst } else { rate.smoothed + (inst - rate.smoothed) * blend };
                rate.done = done;
                rate.at = now;
            }
        }
    }

    pub fn get(&self, id: u32) -> f64 {
        self.0.get(&id).map_or(0.0, |rate| rate.smoothed)
    }
}

/// What the loop samples for the screens.
pub struct View {
    pub status: Status,
    pub rates: Rates,
    pub log: Log,
}

impl View {
    pub fn new(plat: &dyn Platform) -> View {
        View { status: Status::new(plat), rates: Rates::default(), log: Log::default() }
    }
}

/// Storage free space and optional fallback battery read off-thread.
struct Shown {
    sd: Option<Space>,
    nand: Option<Space>,
    battery: Option<Battery>,
}

/// Which background lane updates `Status::battery`.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum BatterySource {
    /// Sampled with space when no status loop runs.
    #[default]
    SpaceLane,
    /// Driven solely by `StatusSampler` via `apply_battery`.
    Sampler,
}

/// Sampled once a second; drawing reads only this.
#[derive(Default)]
pub struct Status {
    pub model: String,
    pub firmware: String,
    /// Bytes of RAM the model is built with.
    pub ram: u64,
    pub ip: String,
    pub nand: Option<Space>,
    pub url: String,
    pub host: Option<String>,
    pub is_serving: bool,
    pub note: Note,
    /// Percent.
    pub battery: Option<u8>,
    pub is_charging: bool,
    pub wifi: u8,
    /// Wi-Fi as the last poll saw it; up at first.
    pub has_wifi: bool,
    pub sd: Option<Space>,
    /// Reads SD and NAND space off-thread.
    space: Lane<Shown>,
    battery_source: BatterySource,
    /// Moves whenever a sample changes what the screens show.
    stamp: u32,
}

/// Sets `field` to `value`; true when that changed it.
fn update<T: PartialEq>(field: &mut T, value: T) -> bool {
    let is_new = *field != value;
    if is_new {
        *field = value;
    }
    is_new
}

impl Status {
    /// The console's fixed facts; the rest come by sampling.
    pub fn new(plat: &dyn Platform) -> Status {
        Status {
            model: plat.model().to_string(),
            firmware: plat.firmware().to_string(),
            ram: installed_ram(plat.is_new_3ds()),
            has_wifi: true,
            ..Status::default()
        }
    }

    /// Moves whenever a sample changed a value.
    pub fn stamp(&self) -> u32 {
        self.stamp
    }

    fn note_change(&mut self, is_changed: bool) {
        self.stamp = self.stamp.wrapping_add(u32::from(is_changed));
    }

    /// The network, read even while the screens are dark.
    pub fn sample_network(&mut self, plat: &dyn Platform, has_wifi: bool) {
        let is_changed = update(&mut self.ip, plat.ip())
            | update(&mut self.wifi, plat.wifi_bars())
            | update(&mut self.has_wifi, has_wifi);
        self.note_change(is_changed);
    }

    /// Gives battery ownership solely to `apply_battery`.
    pub fn use_battery_sampler(&mut self) {
        self.battery_source = BatterySource::Sampler;
    }

    /// Applies a finished storage space read; never clobbers sampler battery.
    pub fn take_space(&mut self, state: &State) {
        let Some(Shown { sd, nand, battery }) = self.space.take() else { return };
        let mut is_changed = update(&mut self.sd, sd) | update(&mut self.nand, nand);
        if self.battery_source == BatterySource::SpaceLane
            && let Some(battery) = battery
        {
            if let Some(level) = battery.level {
                state.note_battery(level, battery.is_charging);
            }
            is_changed |= update(&mut self.battery, battery.level) | update(&mut self.is_charging, battery.is_charging);
        }
        self.note_change(is_changed);
    }

    /// Applies a fresh battery reading from the background sampler.
    pub fn apply_battery(&mut self, state: &State, battery: Battery) {
        self.battery_source = BatterySource::Sampler;
        if let Some(level) = battery.level {
            state.note_battery(level, battery.is_charging);
        }
        let is_changed = update(&mut self.battery, battery.level) | update(&mut self.is_charging, battery.is_charging);
        self.note_change(is_changed);
    }

    /// Starts a storage space read unless one runs.
    fn start_space(&self, app: &App) {
        if !self.space.is_free() {
            return;
        }
        let (sd, plat) = (app.sd.clone(), app.plat.clone());
        let reads_battery = self.battery_source == BatterySource::SpaceLane;
        self.space.start(app, move || Shown {
            sd: sd.space().ok(),
            nand: plat.nand_space(),
            battery: reads_battery.then(|| plat.battery()),
        });
    }

    /// Free space, read off the screen thread.
    pub fn sample_shown(&mut self, app: &App, is_lit: bool) {
        self.take_space(&app.state);
        if !is_lit && !app.state.is_watched() {
            return;
        }
        self.start_space(app);
        self.take_space(&app.state);
    }

    /// Follows the server's own state.
    pub fn follow(&mut self, app: &App) {
        self.take_space(&app.state);
        let host = app.server.as_ref().and_then(Server::host).map(|host| app.address(&host));
        let is_noted = self.note != app.note;
        if is_noted {
            self.note.clone_from(&app.note);
        }
        let is_changed = update(&mut self.url, app.address(&self.ip))
            | update(&mut self.host, host)
            | update(&mut self.is_serving, app.server.is_some());
        self.note_change(is_changed || is_noted);
    }
}

/// The newest lines Home shows; shared until new ones arrive.
pub struct Log {
    seq: u64,
    /// The level the lines were picked at.
    level: Level,
    pub lines: Arc<[LogLine]>,
}

impl Default for Log {
    fn default() -> Log {
        Log { seq: 0, level: Level::default(), lines: Arc::new([]) }
    }
}

/// The colour role of a message kind.
pub fn tone(kind: Kind) -> Tone {
    match kind {
        Kind::Info => Tone::Plain,
        Kind::Success => Tone::Good,
        Kind::Warning => Tone::Warn,
        Kind::Error => Tone::Bad,
    }
}

/// The colour role of a toast kind.
pub fn toast_tone(kind: toast::Kind) -> Tone {
    match kind {
        toast::Kind::Pending => Tone::Muted,
        toast::Kind::Info => tone(Kind::Info),
        toast::Kind::Success => tone(Kind::Success),
        toast::Kind::Warning => tone(Kind::Warning),
        toast::Kind::Error => tone(Kind::Error),
    }
}

/// A log line for the screen.
pub fn log_line(line: &Line) -> LogLine {
    let tone = tone(line.kind());
    let values = line.note.words(language::locale());
    LogLine {
        time: line.time(),
        label: line.note.message.label(),
        values,
        count: line.note.count(),
        tone,
        is_console_only: line.is_console_only,
    }
}

impl Log {
    pub fn pull(&mut self, state: &State) {
        let level = state.settings().home_log;
        if level != self.level {
            // A new level picks from the whole log again.
            *self = Log { level, ..Log::default() };
        }
        let mut arrived = Vec::new();
        self.seq = state.with_log_since(self.seq, |fresh| {
            let seq = fresh.seq;
            // Only the newest can stay on screen.
            arrived.extend(fresh.shown(level).rev().take(LOG_LINES).map(log_line));
            seq
        });
        if arrived.is_empty() {
            return;
        }
        arrived.reverse();
        let kept = self.lines.len().min(LOG_LINES - arrived.len());
        self.lines = self.lines[self.lines.len() - kept..].iter().cloned().chain(arrived).collect();
    }
}
