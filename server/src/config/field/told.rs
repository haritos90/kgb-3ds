//! How a choice's value is worded, whatever its type.

use lang::{Label, Language, Locale};

use super::super::Settings;
use super::{Listed, OFF, Spelled, Spot};

const MEGABYTES_PER_GIGABYTE: u32 = 1024;
const HUNDREDTHS_PER_SECOND: f64 = 100.0;
const HUNDREDTHS_PER_TENTH: u32 = 10;
/// The number a card writes in the marks chosen.
const SAMPLE_NUMBER: f64 = 1_234_567.8;
const SAMPLE_PLACES: usize = 1;

/// Filter deciding whether a parsed choice value is accepted.
pub(in crate::config) trait Allow<T>: Copy + Sync {
    fn allows(&self, value: T) -> bool;
}

/// Accepts every listed value without an indirect predicate.
#[derive(Clone, Copy)]
pub(in crate::config) struct Any;

impl<T> Allow<T> for Any {
    #[inline]
    fn allows(&self, _: T) -> bool {
        true
    }
}

/// Accepts only values matching a predicate function.
pub(in crate::config) struct Only<T: 'static>(pub fn(T) -> bool);

impl<T: 'static> Clone for Only<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Only<T> {}

impl<T: 'static> Allow<T> for Only<T> {
    #[inline]
    fn allows(&self, value: T) -> bool {
        (self.0)(value)
    }
}

/// Per-choice text rendering without a shared enum branch table.
pub(in crate::config) trait TextKind<T: Listed>: Copy + Sync {
    fn text(&self, value: T, spot: Spot, locale: Locale, set: fn(&mut Settings, T)) -> String;

    fn sample(&self, _settings: &Settings, _value: T, _set: fn(&mut Settings, T)) -> Option<String> {
        None
    }
}

/// Its word in the file.
#[derive(Clone, Copy)]
pub(in crate::config) struct Names;

impl<T: Listed> TextKind<T> for Names {
    #[optimize(size)]
    fn text(&self, value: T, _: Spot, _: Locale, _: fn(&mut Settings, T)) -> String {
        value.name().to_string()
    }
}

/// Its file word; the card shows the time now.
pub(in crate::config) struct Formats<T: 'static>(pub fn(u64, T, Language) -> String);

impl<T: 'static> Clone for Formats<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Formats<T> {}

impl<T: Listed> TextKind<T> for Formats<T> {
    #[optimize(size)]
    fn text(&self, value: T, spot: Spot, locale: Locale, _: fn(&mut Settings, T)) -> String {
        match spot.as_card() {
            Spot::Card { now } => (self.0)(now, value, locale.language),
            _ => value.name().to_string(),
        }
    }
}

/// A name of its own, such as a language's.
pub(in crate::config) struct Own<T: 'static>(pub fn(T) -> &'static str);

impl<T: 'static> Clone for Own<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Own<T> {}

impl<T: Listed> TextKind<T> for Own<T> {
    #[optimize(size)]
    fn text(&self, value: T, _: Spot, _: Locale, _: fn(&mut Settings, T)) -> String {
        (self.0)(value).to_string()
    }
}

/// Static spelled labels across spots.
pub(in crate::config) struct Labels<T: 'static>(pub fn(T) -> Spelled);

impl<T: 'static> Clone for Labels<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Labels<T> {}

impl<T: Listed> TextKind<T> for Labels<T> {
    #[optimize(size)]
    fn text(&self, value: T, spot: Spot, locale: Locale, _: fn(&mut Settings, T)) -> String {
        spelled_text((self.0)(value), spot, locale)
    }
}

/// Labels where it has some, else its sample number.
pub(in crate::config) struct Sampled<T: 'static>(pub fn(T) -> Option<Spelled>);

impl<T: 'static> Clone for Sampled<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Sampled<T> {}

impl<T: Listed> TextKind<T> for Sampled<T> {
    #[optimize(size)]
    fn text(&self, value: T, spot: Spot, locale: Locale, set: fn(&mut Settings, T)) -> String {
        if matches!(spot.as_card(), Spot::Card { .. }) {
            return sample_number(locale);
        }
        match (self.0)(value) {
            Some(spelled) => spelled_text(spelled, spot, locale),
            None => written(defaults_in(locale.language), value, set),
        }
    }

    #[optimize(size)]
    fn sample(&self, settings: &Settings, value: T, set: fn(&mut Settings, T)) -> Option<String> {
        (self.0)(value).map(|_| written(*settings, value, set))
    }
}

/// A size in whole megabytes; zero is off.
pub(in crate::config) struct Megabytes<T: 'static>(pub fn(T) -> u32);

impl<T: 'static> Clone for Megabytes<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Megabytes<T> {}

impl<T: Listed> TextKind<T> for Megabytes<T> {
    #[optimize(size)]
    fn text(&self, value: T, spot: Spot, locale: Locale, _: fn(&mut Settings, T)) -> String {
        sized((self.0)(value), spot.as_card(), locale)
    }
}

/// A time in hundredths of a second; zero is off.
pub(in crate::config) struct Hundredths<T: 'static>(pub fn(T) -> u32);

impl<T: 'static> Clone for Hundredths<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Hundredths<T> {}

impl<T: Listed> TextKind<T> for Hundredths<T> {
    #[optimize(size)]
    fn text(&self, value: T, spot: Spot, locale: Locale, _: fn(&mut Settings, T)) -> String {
        timed((self.0)(value), spot.as_card(), locale)
    }
}

/// A time in whole minutes.
pub(in crate::config) struct Minutes<T: 'static>(pub fn(T) -> u32);

impl<T: 'static> Clone for Minutes<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Minutes<T> {}

impl<T: Listed> TextKind<T> for Minutes<T> {
    #[optimize(size)]
    fn text(&self, value: T, spot: Spot, locale: Locale, _: fn(&mut Settings, T)) -> String {
        minuted((self.0)(value), spot.as_card(), locale)
    }
}

#[inline(never)]
#[optimize(size)]
fn spelled_text(spelled: Spelled, spot: Spot, locale: Locale) -> String {
    locale.language.text(spelled.at(spot)).to_string()
}

#[inline(never)]
#[optimize(size)]
fn defaults_in(language: Language) -> Settings {
    Settings { language, ..Settings::default() }
}

#[inline(never)]
#[optimize(size)]
fn written<T>(mut settings: Settings, value: T, set: fn(&mut Settings, T)) -> String {
    set(&mut settings, value);
    sample_number(settings.locale())
}

/// The number a card writes in `locale`'s marks.
#[inline(never)]
#[optimize(size)]
pub(super) fn sample_number(locale: Locale) -> String {
    locale.marks.number(SAMPLE_NUMBER, SAMPLE_PLACES)
}

/// Megabytes, or even gigabytes, in whole units; zero is off.
#[inline(never)]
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
#[inline(never)]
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
#[inline(never)]
#[optimize(size)]
fn minuted(minutes: u32, spot: Spot, locale: Locale) -> String {
    match spot {
        Spot::Row => locale.language.fill(Label::UnitMinutes, &[&locale.marks.count(u64::from(minutes))]),
        _ => locale.counted(Label::SettingPreviewMinutes, minutes as usize),
    }
}
