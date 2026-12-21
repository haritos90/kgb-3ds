//! The battery's use rate, timed from the level's own drops.

use std::time::Duration;

use crate::period::{SAMPLES_STALE, USE_RATE_UNDER_AFTER};

/// Drops after the first that a figure waits for.
const FIGURE_DROPS: u32 = 3;
const SECONDS_PER_HOUR: u32 = 3600;
const SECONDS_PER_MINUTE: f64 = 60.0;
/// Three drops in the wait: a slower drain is under.
pub const UNDER_PER_HOUR: u32 = FIGURE_DROPS * SECONDS_PER_HOUR / USE_RATE_UNDER_AFTER.as_secs() as u32;
/// A cell's mean voltage while it drains, in volts.
const CELL_VOLTS: f64 = 3.7;
const MILLI: f64 = 1000.0;
const TENTHS: f64 = 10.0;
/// Nominal mAh by model code, in `diag::MODELS` order.
const CAPACITY_MAH: [u32; 6] = [1300, 1750, 1400, 1300, 1750, 1300];

/// A model's nominal mAh; the lowest when unknown.
pub fn capacity_mah(model: Option<u8>) -> u32 {
    model.and_then(|code| CAPACITY_MAH.get(usize::from(code))).copied().unwrap_or(CAPACITY_MAH[0])
}

/// Tenths of a watt a drain of `per_hour` takes.
pub fn tenths_of_watts(per_hour: f64, capacity_mah: u32) -> u32 {
    (per_hour / 100.0 * f64::from(capacity_mah) / MILLI * CELL_VOLTS * TENTHS).round() as u32
}

/// One look at the battery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    /// Since an origin the readings share.
    pub at: Duration,
    /// Whole percent.
    pub level: u8,
    pub is_charging: bool,
}

/// A drop of the level: when, and to what.
#[derive(Clone, Copy, Debug)]
struct Step {
    at: Duration,
    level: u8,
}

/// The drops since the first one seen.
#[derive(Clone, Copy, Debug)]
struct Series {
    first: Step,
    latest: Step,
}

/// A figure of use, timed over its window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Figure {
    /// Percent of a full charge an hour.
    pub per_hour: u32,
    /// How long the window was, in whole minutes.
    pub minutes: u32,
    /// The power it takes, from the model's nominal battery.
    pub tenths_of_watts: u32,
}

impl Figure {
    /// The power in watts.
    pub fn watts(self) -> f64 {
        f64::from(self.tenths_of_watts) / TENTHS
    }
}

/// What the use rate says now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// No fresh reading.
    Unread,
    Charging,
    Measuring,
    /// Slower than `UNDER_PER_HOUR`.
    Under,
    Figure(Figure),
}

impl Use {
    /// Its word in the API.
    pub fn as_str(self) -> &'static str {
        match self {
            Use::Unread => "unread",
            Use::Charging => "charging",
            Use::Measuring => "measuring",
            Use::Under => "under",
            Use::Figure(_) => "figure",
        }
    }
}

/// Times the level's drops; one comparison per reading.
#[derive(Debug)]
pub struct Tracker {
    capacity_mah: u32,
    last: Option<Reading>,
    series: Option<Series>,
}

impl Default for Tracker {
    fn default() -> Tracker {
        Tracker { capacity_mah: capacity_mah(None), last: None, series: None }
    }
}

impl Tracker {
    /// Takes the nominal capacity of the console's battery.
    pub fn set_capacity(&mut self, capacity_mah: u32) {
        self.capacity_mah = capacity_mah;
    }

    /// Takes a reading; a broken series starts over.
    pub fn note(&mut self, reading: Reading) {
        let Some(before) = self.last.replace(reading) else { return };
        let is_unbroken = reading.at.checked_sub(before.at).is_some_and(|gap| gap <= SAMPLES_STALE);
        let is_changed = reading.is_charging != before.is_charging || reading.level > before.level;
        if !is_unbroken || is_changed || reading.is_charging {
            self.series = None;
        } else if reading.level < before.level {
            let step = Step { at: reading.at, level: reading.level };
            let first = self.series.map_or(step, |series| series.first);
            self.series = Some(Series { first, latest: step });
        }
    }

    /// The use rate at `now`; unread once the readings stopped.
    pub fn rate(&self, now: Duration) -> Use {
        let fresh = |last: &Reading| now.checked_sub(last.at).is_some_and(|age| age <= SAMPLES_STALE);
        let Some(last) = self.last.filter(fresh) else { return Use::Unread };
        if last.is_charging {
            return Use::Charging;
        }
        let Some(series) = self.series else { return Use::Measuring };
        self.timed(series).unwrap_or_else(|| {
            if last.at.saturating_sub(series.first.at) >= USE_RATE_UNDER_AFTER { Use::Under } else { Use::Measuring }
        })
    }

    /// A figure, or a slow drain, once enough drops came.
    fn timed(&self, series: Series) -> Option<Use> {
        let points = series.first.level.saturating_sub(series.latest.level);
        let window = series.latest.at.saturating_sub(series.first.at);
        if u32::from(points) < FIGURE_DROPS || window.is_zero() {
            return None;
        }
        let per_hour = f64::from(points) * f64::from(SECONDS_PER_HOUR) / window.as_secs_f64();
        if per_hour < f64::from(UNDER_PER_HOUR) {
            return Some(Use::Under);
        }
        let minutes = (window.as_secs_f64() / SECONDS_PER_MINUTE).round().max(1.0) as u32;
        let tenths_of_watts = tenths_of_watts(per_hour, self.capacity_mah);
        Some(Use::Figure(Figure { per_hour: per_hour.round() as u32, minutes, tenths_of_watts }))
    }
}

#[cfg(test)]
mod tests;
