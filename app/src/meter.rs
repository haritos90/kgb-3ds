//! Load, memory and traffic, with a minute of history.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use server::battery::{UNDER_PER_HOUR, Use};
use server::http::{READ_WAITS, READS, WRITE_WAITS, WRITES};
use server::platform::Space;
use ui::Label;
use ui::model::{Gauge, StatusMarks};

use crate::app::App;
use crate::language;
use crate::period::{HISTORY_SAMPLES, SAMPLE_APART, SAMPLES_STALE};
use crate::platform::{Areas, Readings};

const MB: u64 = 1024 * 1024;
/// System core excluded from the CPU status mark.
const SYSTEM_CORE: i32 = 1;
/// Decimals a power figure shows.
const WATTS_PLACES: usize = 1;

/// Counters as they stood at one moment.
struct Counters {
    at: Instant,
    rx: u64,
    tx: u64,
    /// Microseconds the running transfers spent writing.
    writing: u64,
    /// Socket calls, and those that had to wait.
    reads: u32,
    read_waits: u32,
    writes: u32,
    write_waits: u32,
}

impl Counters {
    fn read_at(app: &App, at: Instant) -> Counters {
        let count = |counter: &AtomicU32| counter.load(Ordering::Relaxed);
        Counters {
            at,
            rx: app.state.received_bytes(),
            tx: app.state.sent_bytes(),
            writing: app.state.with_transfers(|list| list.iter().map(|transfer| transfer.writing_micros()).sum()),
            reads: count(&READS),
            read_waits: count(&READ_WAITS),
            writes: count(&WRITES),
            write_waits: count(&WRITE_WAITS),
        }
    }
}

/// Fixed 60-sample ring of percentages, oldest first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ring {
    samples: [u8; HISTORY_SAMPLES],
    next: u8,
    len: u8,
}

impl Default for Ring {
    fn default() -> Ring {
        Ring { samples: [0; HISTORY_SAMPLES], next: 0, len: 0 }
    }
}

impl Ring {
    pub fn push(&mut self, percent: u8) {
        self.samples[usize::from(self.next)] = percent.min(100);
        self.next = ((usize::from(self.next) + 1) % HISTORY_SAMPLES) as u8;
        if usize::from(self.len) < HISTORY_SAMPLES {
            self.len += 1;
        }
    }

    pub fn to_vec(self) -> Vec<u8> {
        let len = usize::from(self.len);
        if len < HISTORY_SAMPLES {
            return self.samples[..len].to_vec();
        }
        let start = usize::from(self.next);
        let mut points = Vec::with_capacity(HISTORY_SAMPLES);
        points.extend_from_slice(&self.samples[start..]);
        points.extend_from_slice(&self.samples[..start]);
        points
    }
}

/// Fixed 186-byte history across Application, System and Base.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct MemoryHistory {
    pub application: Ring,
    pub system: Ring,
    pub base: Ring,
}

/// One core's load in percent; empty if unmeasured.
pub struct Core {
    pub id: i32,
    pub load: VecDeque<u8>,
}

/// Bytes per second in each direction.
pub struct Traffic {
    pub receive: u64,
    pub send: u64,
}

#[derive(Default)]
pub struct Meter {
    last: Option<Counters>,
    /// The newest readings; none before the first sample.
    pub live: Option<Readings>,
    /// Bytes per second.
    pub receive: u64,
    pub send: u64,
    /// Percent of the time spent writing to the card.
    pub card_busy: u8,
    /// Percent of socket reads, and writes, that waited.
    pub read_waits: u8,
    pub write_waits: u8,
    pub cores: Vec<Core>,
    /// Oldest first.
    pub traffic: VecDeque<Traffic>,
    pub memory: MemoryHistory,
}

/// `part` of `whole` in percent; zero of nothing.
pub fn percent(part: u64, whole: u64) -> u8 {
    let part = u128::from(part.min(whole));
    let whole = u128::from(whole);
    (part * 100).checked_div(whole).unwrap_or(0) as u8
}

/// Bytes per second as text.
pub fn rate(bytes: u64) -> String {
    language::fill(Label::RatePerSecond, &[&language::size(bytes)])
}

/// A pool's use, such as "12 / 64 MB".
pub fn used_of(space: Space) -> String {
    let used = space.total.saturating_sub(space.free);
    language::fill(Label::PoolUsed, &[&(used / MB).to_string(), &(space.total / MB).to_string()])
}

/// A memory pool, with its use as a bar.
pub fn pool(label: &str, space: Space) -> Gauge {
    Gauge::new(label, used_of(space)).with_level(percent(space.total.saturating_sub(space.free), space.total))
}

/// Whole megabytes, such as "256 MB".
pub fn megabytes(bytes: u64) -> String {
    language::fill(Label::SizeMegabytes, &[&language::count(bytes / MB)])
}

/// Charge and temperature in one reading.
pub fn power(battery: Option<u8>, is_charging: bool, heat: Option<i8>) -> Gauge {
    let charge = match (battery, is_charging) {
        (Some(level), true) => language::fill(Label::PowerCharging, &[&level.to_string()]),
        (Some(level), false) => language::fill(Label::PercentSmall, &[&level.to_string()]),
        (None, _) => language::UNKNOWN.into(),
    };
    let gauge = Gauge::new(
        language::text(Label::GaugeBattery),
        heat.map_or(charge.clone(), |degrees| language::fill(Label::PowerHeat, &[&charge, &degrees.to_string()])),
    );
    battery.map_or(gauge.clone(), |level| gauge.with_level(level))
}

/// The battery's use rate as one value.
pub fn use_rate(rate: Use) -> String {
    match rate {
        Use::Unread => language::UNKNOWN.into(),
        Use::Charging => language::string(Label::DiagUseRateCharging),
        Use::Measuring => language::string(Label::DiagUseRateMeasuring),
        Use::Under => language::fill(Label::DiagUseRateUnder, &[&language::count(UNDER_PER_HOUR.into())]),
        Use::Figure(figure) => language::fill(
            Label::DiagUseRateFigure,
            &[
                &language::count(figure.per_hour.into()),
                &language::decimal(figure.watts(), WATTS_PLACES),
                &language::count(figure.minutes.into()),
            ],
        ),
    }
}

fn push<T>(history: &mut VecDeque<T>, value: T) {
    if history.len() == HISTORY_SAMPLES {
        history.pop_front();
    }
    history.push_back(value);
}

impl Meter {
    /// Takes a reading; call once a second while shown.
    pub fn sample(&mut self, app: &App) {
        self.sample_at(app, Instant::now());
    }

    /// Whether the latest reading is older than the stale-gap limit.
    pub fn is_stale(&self, at: Instant) -> bool {
        self.last.as_ref().is_some_and(|before| at.saturating_duration_since(before.at) > SAMPLES_STALE)
    }

    /// Clears readings older than the stale-gap limit.
    pub fn drop_stale(&mut self, at: Instant) {
        if self.is_stale(at) {
            *self = Meter::default();
        }
    }

    /// Takes a reading at `at`; resets after a stale gap.
    pub(crate) fn sample_at(&mut self, app: &App, at: Instant) {
        let now = Counters::read_at(app, at);
        let gap = self.last.as_ref().map(|before| now.at.duration_since(before.at));
        if gap.is_some_and(|gap| gap < SAMPLE_APART) {
            return;
        }
        self.drop_stale(now.at);
        if let Some(before) = &self.last {
            let seconds = now.at.duration_since(before.at).as_secs_f64();
            let per_second = |new: u64, old: u64| (new.saturating_sub(old) as f64 / seconds) as u64;
            let waited = |waits: u32, all: u32| percent(u64::from(waits), u64::from(all));
            let since = |new: u32, old: u32| new.wrapping_sub(old);
            self.receive = per_second(now.rx, before.rx);
            self.send = per_second(now.tx, before.tx);
            // Microseconds of writing per second, as a percentage.
            self.card_busy = (per_second(now.writing, before.writing) / 10_000).min(100) as u8;
            self.read_waits = waited(since(now.read_waits, before.read_waits), since(now.reads, before.reads));
            self.write_waits = waited(since(now.write_waits, before.write_waits), since(now.writes, before.writes));
        }
        let live = app.plat.readings();
        for reading in &live.cores {
            let known = self.cores.iter().position(|core| core.id == reading.core);
            let core = known.unwrap_or_else(|| {
                self.cores.push(Core { id: reading.core, load: VecDeque::new() });
                self.cores.len() - 1
            });
            if let Some(percent) = reading.percent {
                push(&mut self.cores[core].load, percent);
            }
        }
        let area_percent = |space: Space| percent(space.total.saturating_sub(space.free), space.total);
        let Areas { application, system, base } = live.memory.areas;
        self.memory.application.push(area_percent(application));
        self.memory.system.push(area_percent(system));
        self.memory.base.push(area_percent(base));
        push(&mut self.traffic, Traffic { receive: self.receive, send: self.send });
        self.live = Some(live);
        self.last = Some(now);
    }

    /// Maximum estimated load across currently measured non-system cores.
    pub fn cpu_percent(&self) -> Option<u8> {
        self.live
            .as_ref()?
            .cores
            .iter()
            .filter(|core| core.core != SYSTEM_CORE)
            .filter_map(|core| core.percent)
            .max()
            .map(|load| load.min(100))
    }

    /// Whole-percent region RAM across Application, System and Base.
    pub fn ram_percent(&self) -> Option<u8> {
        let Areas { application, system, base } = self.live.as_ref()?.memory.areas;
        let areas = [application, system, base];
        if areas.iter().any(|area| area.total == 0) {
            return None;
        }
        let used: u128 = areas.iter().map(|area| u128::from(area.total.saturating_sub(area.free))).sum();
        let total: u128 = areas.iter().map(|area| u128::from(area.total)).sum();
        Some((used.min(total) * 100 / total) as u8)
    }

    /// Quantized CPU and RAM gauges for the status bar.
    pub fn status_marks(&self) -> StatusMarks {
        StatusMarks::from_percents(self.cpu_percent(), self.ram_percent())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use server::battery::Figure;
    use server::lock::LockExt;
    use server::platform::CoreLoad;
    use ui::model::{MarkBand, MarkGauge};

    use super::*;
    use crate::platform::Memory;
    use crate::tests::{Bench, PATIENCE, answered};

    impl Meter {
        /// One tick, due for a reading; other ticks never are.
        pub(crate) fn step(bench: &mut Bench, is_lit: bool) {
            bench.nav.meter.last_read(Instant::now().checked_sub(SAMPLE_APART).unwrap());
            bench.nav.tick(&bench.app, is_lit);
            Meter::keep(bench);
        }

        /// Keeps the readings fresh, however slow the test.
        pub(crate) fn keep(bench: &mut Bench) {
            bench.nav.meter.last_read(Instant::now() + PATIENCE);
        }

        fn last_read(&mut self, at: Instant) {
            self.last.iter_mut().for_each(|last| last.at = at);
        }
    }

    fn space(used: u64, total: u64) -> Space {
        Space { free: total.saturating_sub(used) * MB, total: total * MB }
    }

    fn areas(app: (u64, u64), sys: (u64, u64), base: (u64, u64)) -> Areas {
        Areas { application: space(app.0, app.1), system: space(sys.0, sys.1), base: space(base.0, base.1) }
    }

    #[test]
    fn the_use_rate_reads_as_one_value() {
        let figure = Use::Figure(Figure { per_hour: 24, minutes: 8, tenths_of_watts: 12 });
        let words = [Use::Unread, Use::Charging, Use::Measuring, Use::Under, figure].map(use_rate);
        assert_eq!(words, ["--", "Charging", "Measuring", "Under 6 %/h", "24 %/h, about 1.2 W (last 8 min)"]);
    }

    #[test]
    fn memory_history_keeps_sixty_one_second_samples_per_area() {
        assert_eq!(size_of::<Ring>(), 62);
        assert_eq!(size_of::<MemoryHistory>(), 186);
        let bench = Bench::new("meter-ring", Some(&answered()));
        let mut meter = Meter::default();
        let start = Instant::now();
        for i in 0..=HISTORY_SAMPLES as u64 {
            *bench.fake.memory.locked() = Memory {
                areas: areas((i, 100), ((i + 10).min(100), 100), ((i + 20).min(100), 100)),
                ..Memory::default()
            };
            meter.sample_at(&bench.app, start + Duration::from_secs(i));
        }
        let app_points = meter.memory.application.to_vec();
        assert_eq!(app_points.len(), HISTORY_SAMPLES);
        assert_eq!(app_points.first().copied(), Some(1));
        assert_eq!(app_points.last().copied(), Some(60));
        assert_eq!(meter.memory.system.to_vec().first().copied(), Some(11));
        assert_eq!(meter.memory.base.to_vec().first().copied(), Some(21));
    }

    #[test]
    fn memory_history_uses_each_areas_own_fixed_percent_scale() {
        let bench = Bench::new("meter-scale", Some(&answered()));
        let mut meter = Meter::default();
        let start = Instant::now();
        *bench.fake.memory.locked() = Memory {
            areas: Areas {
                application: Space { free: 0, total: 0 },
                system: Space { free: 100 * MB, total: 100 * MB },
                base: Space { free: 0, total: 32 * MB },
            },
            ..Memory::default()
        };
        meter.sample_at(&bench.app, start);
        *bench.fake.memory.locked() = Memory { areas: areas((31, 124), (10, 100), (16, 32)), ..Memory::default() };
        meter.sample_at(&bench.app, start + Duration::from_secs(1));
        assert_eq!(meter.memory.application.to_vec(), [0, 25]);
        assert_eq!(meter.memory.system.to_vec(), [0, 10]);
        assert_eq!(meter.memory.base.to_vec(), [100, 50]);
    }

    #[test]
    fn memory_history_resets_instead_of_joining_a_stale_gap() {
        let bench = Bench::new("meter-stale", Some(&answered()));
        let mut meter = Meter::default();
        let start = Instant::now();
        *bench.fake.memory.locked() = Memory { areas: areas((50, 100), (40, 100), (30, 100)), ..Memory::default() };
        meter.sample_at(&bench.app, start);
        meter.sample_at(&bench.app, start + Duration::from_secs(1));
        assert_eq!(meter.memory.application.to_vec(), [50, 50]);
        *bench.fake.memory.locked() = Memory { areas: areas((80, 100), (70, 100), (60, 100)), ..Memory::default() };
        meter.sample_at(&bench.app, start + Duration::from_secs(1) + SAMPLES_STALE + Duration::from_millis(100));
        assert_eq!(meter.memory.application.to_vec(), [80]);
        assert_eq!(meter.memory.system.to_vec(), [70]);
        assert_eq!(meter.memory.base.to_vec(), [60]);
    }

    #[test]
    fn cpu_mark_uses_the_busiest_measured_core_only() {
        let bench = Bench::new("meter-cpu-new", Some(&answered()));
        *bench.fake.cores.locked() = vec![
            CoreLoad { core: 0, percent: Some(18) },
            CoreLoad { core: 1, percent: None },
            CoreLoad { core: 2, percent: Some(84) },
            CoreLoad { core: 3, percent: Some(9) },
        ];
        let mut meter = Meter::default();
        meter.sample_at(&bench.app, Instant::now());
        assert_eq!(meter.cpu_percent(), Some(84));
        assert_eq!(meter.status_marks().cpu, Some(MarkGauge { rows: 9, band: MarkBand::Warning }));
    }

    #[test]
    fn old_3ds_cpu_mark_uses_only_measured_core_zero() {
        let bench = Bench::old_3ds("meter-cpu-old", &answered());
        *bench.fake.cores.locked() = vec![CoreLoad { core: 0, percent: Some(62) }, CoreLoad { core: 1, percent: None }];
        let mut meter = Meter::default();
        meter.sample_at(&bench.app, Instant::now());
        assert_eq!(meter.cpu_percent(), Some(62));
        assert_eq!(meter.status_marks().cpu, Some(MarkGauge { rows: 7, band: MarkBand::Normal }));
    }

    #[test]
    fn cpu_mark_is_unknown_when_no_core_is_measured() {
        let bench = Bench::new("meter-cpu-unknown", Some(&answered()));
        let mut meter = Meter::default();
        assert_eq!(meter.cpu_percent(), None);
        assert_eq!(meter.status_marks().cpu, None);
        *bench.fake.cores.locked() = vec![CoreLoad { core: 0, percent: None }, CoreLoad { core: 1, percent: None }];
        meter.sample_at(&bench.app, Instant::now());
        assert_eq!(meter.cpu_percent(), None);
        assert_eq!(meter.status_marks().cpu, None);
    }

    #[test]
    fn ram_mark_sums_used_and_total_across_all_three_areas() {
        let bench = Bench::new("meter-ram-sum", Some(&answered()));
        *bench.fake.memory.locked() = Memory {
            heap: space(55, 55),
            linear: space(4, 4),
            limit: space(64, 64),
            areas: areas((64, 124), (70, 100), (26, 32)),
        };
        let mut meter = Meter::default();
        meter.sample_at(&bench.app, Instant::now());
        assert_eq!(meter.ram_percent(), Some(62));
        assert_eq!(meter.status_marks().ram, Some(MarkGauge { rows: 7, band: MarkBand::Normal }));
    }

    #[test]
    fn ram_mark_is_unknown_without_a_complete_area_reading() {
        let bench = Bench::new("meter-ram-incomplete", Some(&answered()));
        let mut meter = Meter::default();
        assert_eq!(meter.ram_percent(), None);
        let start = Instant::now();
        // Two populated areas and one zero-total area stay unknown.
        *bench.fake.memory.locked() = Memory { areas: areas((64, 124), (70, 100), (0, 0)), ..Memory::default() };
        meter.sample_at(&bench.app, start);
        assert_eq!(meter.ram_percent(), None);
        assert_eq!(meter.status_marks().ram, None);
    }

    #[test]
    fn cpu_mark_ignores_system_core_even_when_reported() {
        let bench = Bench::new("meter-cpu-c1-filter", Some(&answered()));
        let mut meter = Meter::default();
        let start = Instant::now();
        *bench.fake.cores.locked() =
            vec![CoreLoad { core: 0, percent: Some(25) }, CoreLoad { core: 1, percent: Some(95) }];
        meter.sample_at(&bench.app, start);
        assert_eq!(meter.cpu_percent(), Some(25));
        *bench.fake.cores.locked() = vec![CoreLoad { core: 1, percent: Some(95) }];
        meter.sample_at(&bench.app, start + Duration::from_secs(1));
        assert_eq!(meter.cpu_percent(), None);
    }

    #[test]
    fn large_memory_totals_compute_percent_without_overflow() {
        assert_eq!(percent(u64::MAX / 2, u64::MAX), 49);
        assert_eq!(percent(u64::MAX / 2, u64::MAX - 1), 50);
        assert_eq!(percent(u64::MAX, u64::MAX), 100);
        let bench = Bench::new("meter-ram-overflow", Some(&answered()));
        let big = u64::MAX / 2;
        let quarter = big / 4;
        let area = Space { free: quarter, total: big };
        *bench.fake.memory.locked() =
            Memory { areas: Areas { application: area, system: area, base: area }, ..Memory::default() };
        let mut meter = Meter::default();
        meter.sample_at(&bench.app, Instant::now());
        assert_eq!(meter.ram_percent(), Some(75));
    }
}
