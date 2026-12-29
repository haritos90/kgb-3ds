//! The language and number marks every text is in.

use std::sync::atomic::{AtomicUsize, Ordering};

use server::config::Settings;
use server::failure::{Failure, Fault};
use server::time::{self, DateFormat, Formats, TimeFormat};
use ui::lang::{NumberFormat, capitalized};
use ui::{Label, Language, Locale};

/// Stands in for a value that is not known.
pub const UNKNOWN: &str = "--";
/// Shown while a value is read.
pub const PENDING: &str = "…";

/// The place of the language in `Language::ALL`.
static CURRENT: AtomicUsize = AtomicUsize::new(0);
/// The place of the number format in `NumberFormat::ALL`.
static NUMBER_FORMAT: AtomicUsize = AtomicUsize::new(0);

/// The choice stored at `place` among `all`.
fn chosen<T: Copy + Default>(all: &[T], place: &AtomicUsize) -> T {
    all.get(place.load(Ordering::Relaxed)).copied().unwrap_or_default()
}

/// Where `value` stands among `all`.
fn place<T: Copy + PartialEq>(all: &[T], value: T) -> usize {
    all.iter().position(|known| *known == value).unwrap_or_default()
}

/// The language selected in the settings.
#[inline(never)]
pub fn current() -> Language {
    chosen(&Language::ALL, &CURRENT)
}

/// The language with the marks its numbers carry.
#[inline(never)]
pub fn locale() -> Locale {
    Locale::new(current(), chosen(&NumberFormat::ALL, &NUMBER_FORMAT))
}

/// Sets the language and marks of every text from `settings`.
#[inline(never)]
pub fn set(settings: &Settings) {
    CURRENT.store(place(&Language::ALL, settings.language), Ordering::Relaxed);
    NUMBER_FORMAT.store(place(&NumberFormat::ALL, settings.number_format), Ordering::Relaxed);
}

#[inline(never)]
pub fn text(label: Label) -> &'static str {
    current().text(label)
}

#[inline(never)]
pub fn string(label: Label) -> String {
    text(label).to_string()
}

/// The label's text with `fills` in its gaps.
#[inline(never)]
pub fn fill(label: Label, fills: &[&str]) -> String {
    current().fill(label, fills)
}

/// The counted label's form for `n`, filled with `n`.
#[inline(never)]
pub fn counted(label: Label, n: usize) -> String {
    locale().counted(label, n)
}

/// The counted label's form for `n`, filled with `values`.
#[inline(never)]
pub fn counted_with(label: Label, n: usize, values: &[&str]) -> String {
    current().counted_with(label, n, values)
}

/// A whole number, its thousands set apart.
#[inline(never)]
pub fn count(n: u64) -> String {
    locale().marks.count(n)
}

/// `value` with `places` decimals.
#[inline(never)]
pub fn decimal(value: f64, places: usize) -> String {
    locale().marks.number(value, places)
}

/// A day in `format`, its month named in the language.
#[inline(never)]
pub fn date(seconds: u64, format: DateFormat) -> String {
    time::format_date(seconds, format, current())
}

/// A time of day in `format`, in the language.
#[inline(never)]
pub fn clock(seconds: u64, format: TimeFormat) -> String {
    time::format_time(seconds, format, current())
}

/// A date and time, joined as the language joins them.
#[inline(never)]
pub fn moment(seconds: u64, date: DateFormat, time: TimeFormat) -> String {
    time::format_moment(seconds, date, time, current())
}

/// Time on `now`'s day, else tight date and time.
#[inline(never)]
pub fn recent(seconds: u64, now: u64, formats: Formats) -> String {
    time::format_recent(seconds, now, formats, current())
}

/// A byte count in the unit that fits.
#[inline(never)]
pub fn size(bytes: u64) -> String {
    ui::screens::size(bytes, locale())
}

/// A fault's cause alone, such as "Exists already".
#[inline(never)]
pub fn cause(fault: &Fault) -> String {
    capitalized(&fault.cause(current()))
}

/// A failure's way out alone, such as "Try again".
#[inline(never)]
pub fn advice(failure: Failure) -> String {
    capitalized(failure.fix(current()))
}
