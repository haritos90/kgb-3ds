//! How a choice's value is worded, whatever its type.

use lang::{Label, Locale};

use super::{OFF, Spelled, Spot};

const MEGABYTES_PER_GIGABYTE: u32 = 1024;
const HUNDREDTHS_PER_SECOND: f64 = 100.0;
const HUNDREDTHS_PER_TENTH: u32 = 10;
/// The number a card writes in the marks chosen.
const SAMPLE_NUMBER: f64 = 1_234_567.8;
const SAMPLE_PLACES: usize = 1;

/// What a choice's value says.
pub(super) enum Told {
    Sample,
    Label(Spelled),
    Name(&'static str),
    Megabytes(u32),
    Hundredths(u32),
    Minutes(u32),
}

impl Told {
    #[inline(never)]
    #[optimize(size)]
    pub(super) fn text(self, spot: Spot, locale: Locale) -> String {
        match self {
            Told::Sample => sample_number(locale),
            Told::Label(spelled) => locale.language.text(spelled.at(spot)).to_string(),
            Told::Name(name) => name.to_string(),
            Told::Megabytes(megabytes) => sized(megabytes, spot.as_card(), locale),
            Told::Hundredths(hundredths) => timed(hundredths, spot.as_card(), locale),
            Told::Minutes(minutes) => minuted(minutes, spot.as_card(), locale),
        }
    }
}

/// The number a card writes in `locale`'s marks.
#[optimize(size)]
pub(super) fn sample_number(locale: Locale) -> String {
    locale.marks.number(SAMPLE_NUMBER, SAMPLE_PLACES)
}

/// Megabytes, or even gigabytes, in whole units; zero is off.
#[optimize(size)]
fn sized(megabytes: u32, spot: Spot, locale: Locale) -> String {
    let (language, count) = (locale.language, |n: u32| locale.marks.count(u64::from(n)));
    match megabytes {
        0 => language.text(OFF.at(spot)).to_string(),
        _ if megabytes.is_multiple_of(MEGABYTES_PER_GIGABYTE) => {
            language.fill(Label::SizeGigabytes, &[&count(megabytes / MEGABYTES_PER_GIGABYTE)])
        }
        _ => language.fill(Label::SizeMegabytes, &[&count(megabytes)]),
    }
}

/// Seconds: two decimals only for hundredths; zero is off.
#[optimize(size)]
fn timed(hundredths: u32, spot: Spot, locale: Locale) -> String {
    let places = if hundredths.is_multiple_of(HUNDREDTHS_PER_TENTH) { 1 } else { 2 };
    match hundredths {
        0 => locale.language.text(OFF.at(spot)).to_string(),
        _ => locale
            .language
            .fill(Label::UnitSeconds, &[&locale.marks.number(f64::from(hundredths) / HUNDREDTHS_PER_SECOND, places)]),
    }
}

/// Minutes: short on the row, counted elsewhere.
#[optimize(size)]
fn minuted(minutes: u32, spot: Spot, locale: Locale) -> String {
    match spot {
        Spot::Row => locale.language.fill(Label::UnitMinutes, &[&locale.marks.count(u64::from(minutes))]),
        _ => locale.counted(Label::SettingPreviewMinutes, minutes as usize),
    }
}
