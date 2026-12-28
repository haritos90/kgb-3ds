//! Transfer sizes and speed figures as text and JSON.

use std::time::Duration;

use lang::{Label, Language, Locale};

use super::Transfer;
use crate::json::Object;
use crate::period::RATED_AFTER;

/// Transfers this large are logged with their speed.
pub const LARGE_TRANSFER_BYTES: u64 = 1024 * 1024;
const KIBIBYTE: f64 = 1024.0;
/// Log units past bytes, each 1024 times the one before.
const SIZE_UNITS: [Label; 4] =
    [Label::SizeLogKilobytes, Label::SizeLogMegabytes, Label::SizeLogGigabytes, Label::SizeLogTerabytes];
/// Decimals a log line's size shows past bytes.
const SIZE_PLACES: usize = 1;

/// Compact size for log lines, such as `3.1M`.
pub fn human(n: u64, locale: Locale) -> String {
    let Locale { language, marks } = locale;
    if n < 1024 {
        return language.fill(Label::SizeLogBytes, &[&marks.count(n)]);
    }
    let mut value = n as f64 / KIBIBYTE;
    let mut i = 0;
    while value >= KIBIBYTE && i < SIZE_UNITS.len() - 1 {
        value /= KIBIBYTE;
        i += 1;
    }
    language.fill(SIZE_UNITS[i], &[&marks.number(value, SIZE_PLACES)])
}

/// A size as a failure's detail writes it.
pub fn detail_size(n: u64) -> String {
    human(n, Language::DEFAULT.locale())
}

/// A transfer's size and speed, for its log line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Figures {
    pub bytes: u64,
    /// Bytes a second, once timed long enough.
    pub rate: Option<u64>,
    /// Percent of the time spent writing to the card.
    pub busy: Option<u8>,
}

impl Figures {
    /// Size and average speed of `bytes` moved in `elapsed`.
    pub fn timed(bytes: u64, elapsed: Duration) -> Figures {
        if elapsed < RATED_AFTER || bytes < LARGE_TRANSFER_BYTES {
            return Figures { bytes, rate: None, busy: None };
        }
        let rate = (bytes as f64 / elapsed.as_secs_f64().max(0.001)) as u64;
        Figures { bytes, rate: Some(rate), busy: None }
    }

    pub fn text(self, locale: Locale) -> String {
        let (size, rate) = (human(self.bytes, locale), self.rate.map(|rate| human(rate, locale)));
        let language = locale.language;
        match (rate, self.busy) {
            (Some(rate), Some(busy)) => {
                language.fill(Label::FiguresBusy, &[&size, &rate, &locale.marks.count(u64::from(busy))])
            }
            (Some(rate), None) => language.fill(Label::FiguresRated, &[&size, &rate]),
            (None, _) => size,
        }
    }

    /// Bytes, and the speed when timed.
    pub fn json(self) -> Object {
        let obj = Object::new().number("bytes", self.bytes).optional_number("rate", self.rate);
        obj.optional_number("busy", self.busy.map(u64::from))
    }
}
impl Transfer {
    /// Average bytes per second of this transfer.
    pub fn rate(&self) -> u64 {
        let moved = self.moved().saturating_sub(self.base());
        (moved as f64 / self.started().elapsed().as_secs_f64().max(0.001)) as u64
    }

    /// Size and average speed, as the log shows them.
    pub fn figures(&self) -> Figures {
        let bytes = self.done();
        let elapsed = self.started().elapsed();
        if elapsed < RATED_AFTER || bytes.saturating_sub(self.base()) < LARGE_TRANSFER_BYTES {
            return Figures { bytes, rate: None, busy: None };
        }
        let busy = self.writing_micros() as f64 / 1e6 / elapsed.as_secs_f64();
        let busy = (busy > 0.0).then(|| (busy * 100.0).min(100.0).round() as u8);
        Figures { bytes, rate: Some(self.rate()), busy }
    }
}
