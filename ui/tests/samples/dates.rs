//! Sample days, written by the app's formatter.

use std::cell::{Cell, RefCell};

use server::time::{self, DateFormat, TimeFormat};

/// 00:59:59, 12:59:59 and 23:59:59: the widest of each half day.
#[cfg(test)]
const LATE_MORNING: u64 = 3599;
#[cfg(test)]
const LATE_AFTERNOON: u64 = 12 * 3600 + 3599;
#[cfg(test)]
const LATE_NIGHT: u64 = 23 * 3600 + 3599;

/// A day only formats fixed by a sample write.
pub const TODAY: &str = "2026-11-27";

thread_local! {
    static FORMAT: Cell<DateFormat> = const { Cell::new(DateFormat::DayMonthNameYear) };
    static SHOWN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Writes the samples' dates in `format` from now on.
pub fn set(format: DateFormat) {
    FORMAT.set(format);
}

/// The days written since the last call; none repeat.
#[cfg(test)]
pub fn take_shown() -> Vec<String> {
    let mut days = SHOWN.take();
    days.sort();
    days.dedup();
    days
}

fn seconds(day: &str) -> u64 {
    time::parse_day(day).unwrap_or_default()
}

fn shown(day: &str) -> u64 {
    SHOWN.with_borrow_mut(|shown| shown.push(day.into()));
    seconds(day)
}

/// `day` in `format`, whole.
pub fn full_in(day: &str, format: DateFormat) -> String {
    time::format_date(seconds(day), format, super::texts::language())
}

/// `day` in the format set.
pub fn full(day: &str) -> String {
    time::format_date(shown(day), FORMAT.get(), super::texts::language())
}

/// `day` in the format set, uncounted: measured only.
pub fn measured(day: &str) -> String {
    time::format_date(seconds(day), FORMAT.get(), super::texts::language())
}

/// `text` with each `{YYYY-MM-DD}` written whole in the format set.
pub fn with(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('{') {
        let (day, tail) = after.split_once('}').unwrap_or((after, ""));
        out.push_str(before);
        out.push_str(&full(day));
        rest = tail;
    }
    out + rest
}

/// Each month's 28th in each format.
#[cfg(test)]
pub fn every() -> Vec<String> {
    let days = (1..=12).map(|number| seconds(&format!("2026-{number:02}-28")));
    let language = super::texts::language();
    days.flat_map(|day| DateFormat::ALL.map(|format| time::format_date(day, format, language))).collect()
}

/// Late times of each half day in each format.
#[cfg(test)]
pub fn every_time() -> Vec<String> {
    let late = [LATE_MORNING, LATE_AFTERNOON, LATE_NIGHT];
    late.into_iter().flat_map(|seconds| TimeFormat::ALL.map(|format| clock(seconds, format))).collect()
}

/// `seconds` after midnight in `format`.
pub fn clock(seconds: u64, format: TimeFormat) -> String {
    time::format_time(seconds, format, super::texts::language())
}
