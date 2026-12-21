//! Setting kinds: how values read, write, list and show.

use std::borrow::Cow;
use std::io;
use std::str::FromStr;

use lang::{Label, Language, Locale};

use super::Folder;
use super::{AppPassword, Offer, Pin, Settings};
use crate::time::Zone;

mod secret;

pub(super) use secret::{PasswordCode, PinCode};

/// Words read as on; the first is written.
const ON_WORDS: [&str; 4] = ["on", "true", "1", "yes"];
/// Words read as off; the first is written.
const OFF_WORDS: [&str; 4] = ["off", "false", "0", "no"];
const MEGABYTES_PER_GIGABYTE: u32 = 1024;
const HUNDREDTHS_PER_SECOND: f64 = 100.0;
const HUNDREDTHS_PER_TENTH: u32 = 10;
/// The number a card writes in the marks chosen.
const SAMPLE_NUMBER: f64 = 1_234_567.8;
const SAMPLE_PLACES: usize = 1;
/// Off, as a listed value spells it.
pub(super) const OFF: Spelled = Spelled { row: Label::ValueOff, ..Spelled::plain(Label::SettingPreviewOff) };

/// What a setting holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// On or off.
    Switch,
    /// One value of a list.
    Choice,
    /// A number offered from a list.
    Number,
    /// Six digits; its row's action makes new ones.
    Pin,
    /// The app password; its row makes a new one.
    Password,
    /// Signs every browser out; holds nothing.
    SignOut,
    /// A folder on the card, typed.
    Folder,
    /// A place or a plain offset from UTC.
    Zone,
}

/// A setting's value, whatever its kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Switch(bool),
    /// Its place in the choice's values.
    Choice(usize),
    /// None while unset.
    Number(Option<i64>),
    Pin(Option<Pin>),
    Password(Option<AppPassword>),
    Folder(Folder),
    /// None while unset.
    Zone(Option<Zone>),
    /// What an action holds.
    Nothing,
}

/// Where a value is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Row,
    /// The pop-up list.
    List,
    /// The top screen's card at `now` seconds.
    Card {
        now: u64,
    },
    /// A start question: the card's text, or a long one.
    Question {
        now: u64,
    },
}

impl Spot {
    /// The card's spot, which a question falls back to.
    fn as_card(self) -> Spot {
        match self {
            Spot::Question { now } => Spot::Card { now },
            spot => spot,
        }
    }
}

/// A value's labels: on its row, list, card and question.
#[derive(Clone, Copy, Debug)]
pub(super) struct Spelled {
    pub row: Label,
    pub list: Label,
    pub card: Label,
    /// A question's longer words, where the card's are short.
    pub long: Option<Label>,
}

impl Spelled {
    /// The same label everywhere.
    pub const fn plain(label: Label) -> Spelled {
        Spelled { row: label, list: label, card: label, long: None }
    }

    fn at(self, spot: Spot) -> Label {
        match spot {
            Spot::Row => self.row,
            Spot::List => self.list,
            Spot::Card { .. } => self.card,
            Spot::Question { .. } => self.long.unwrap_or(self.card),
        }
    }
}

/// How a setting is read, written, listed and shown.
pub(super) trait Field: Sync {
    fn kind(&self) -> Kind;
    fn value(&self, settings: &Settings) -> Value;
    fn set(&self, settings: &mut Settings, value: Value);
    /// The value a file `word` names; none when bad.
    fn read(&self, word: &str) -> Option<Value>;
    /// The value's word in the file.
    fn word(&self, value: Value) -> Cow<'static, str>;
    /// The values its list offers.
    fn offer(&self, settings: &Settings, default: &Settings) -> Offer<Value>;
    fn text(&self, value: Value, spot: Spot, locale: Locale) -> String;
    /// The card's text once `value` is chosen; mostly none.
    fn sample(&self, _settings: &Settings, _value: Value) -> Option<String> {
        None
    }
    /// Makes a new value besides `besides`; only secrets have one.
    fn renew(
        &self,
        _settings: &mut Settings,
        _besides: &[Pin],
        _random: &mut dyn FnMut(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        Ok(())
    }
}

/// A row that acts at once: never read or written.
pub(super) struct SignOut;

impl Field for SignOut {
    fn kind(&self) -> Kind {
        Kind::SignOut
    }

    fn value(&self, _: &Settings) -> Value {
        Value::Nothing
    }

    fn set(&self, _: &mut Settings, _: Value) {}

    fn read(&self, _: &str) -> Option<Value> {
        None
    }

    fn word(&self, _: Value) -> Cow<'static, str> {
        Cow::Borrowed("")
    }

    fn offer(&self, _: &Settings, _: &Settings) -> Offer<Value> {
        Offer::default()
    }

    fn text(&self, _: Value, _: Spot, _: Locale) -> String {
        String::new()
    }
}

/// On or off, written `on` and `off`.
pub(super) struct Switch {
    pub get: fn(&Settings) -> bool,
    pub set: fn(&mut Settings, bool),
}

fn is_on(value: Value) -> bool {
    value == Value::Switch(true)
}

impl Field for Switch {
    fn kind(&self) -> Kind {
        Kind::Switch
    }

    fn value(&self, settings: &Settings) -> Value {
        Value::Switch((self.get)(settings))
    }

    fn set(&self, settings: &mut Settings, value: Value) {
        if let Value::Switch(on) = value {
            (self.set)(settings, on);
        }
    }

    fn read(&self, word: &str) -> Option<Value> {
        let on = ON_WORDS.contains(&word).then_some(true);
        on.or_else(|| OFF_WORDS.contains(&word).then_some(false)).map(Value::Switch)
    }

    fn word(&self, value: Value) -> Cow<'static, str> {
        Cow::Borrowed(if is_on(value) { ON_WORDS[0] } else { OFF_WORDS[0] })
    }

    /// The default first.
    fn offer(&self, settings: &Settings, default: &Settings) -> Offer<Value> {
        let first = (self.get)(default);
        Offer::listed(vec![Value::Switch(first), Value::Switch(!first)], &self.value(settings), &self.value(default))
    }

    fn text(&self, value: Value, _: Spot, locale: Locale) -> String {
        locale.language.text(if is_on(value) { Label::ValueOn } else { Label::ValueOff }).to_string()
    }
}

/// A type a choice lists, named in the file.
pub(super) trait Listed: Copy + PartialEq + Sync + 'static {
    /// Every value, in list order.
    const VALUES: &'static [Self];
    /// Its word in the settings file.
    fn name(self) -> &'static str;

    /// The value `word` names; some read earlier words too.
    fn named(word: &str) -> Option<Self> {
        Self::VALUES.iter().copied().find(|value| value.name() == word)
    }
}

/// The place of `value` in its type's list.
fn place<T: Listed>(value: T) -> usize {
    T::VALUES.iter().position(|known| *known == value).unwrap_or_default()
}

/// How a choice's values read on screen.
pub(super) enum Texts<T: 'static> {
    /// Its word in the file.
    Names,
    /// Its file word; the card shows the time now.
    Formats(fn(u64, T, Language) -> String),
    /// A name of its own, such as a language's.
    Own(fn(T) -> &'static str),
    Labels(fn(T) -> Spelled),
    /// Labels where it has some, else its sample number.
    Sampled(fn(T) -> Option<Spelled>),
    /// A size in whole megabytes; zero is off.
    Megabytes(fn(T) -> u32),
    /// A time in hundredths of a second; zero is off.
    Hundredths(fn(T) -> u32),
    /// A time in whole minutes.
    Minutes(fn(T) -> u32),
}

/// One value of a list.
pub(super) struct Choice<T: 'static> {
    pub get: fn(&Settings) -> T,
    pub set: fn(&mut Settings, T),
    pub texts: Texts<T>,
    /// What an unknown word reads as; none skips it.
    pub otherwise: Option<T>,
    /// Whether the file may hold it.
    pub is_allowed: fn(T) -> bool,
}

impl<T: Listed> Choice<T> {
    /// Named by its words, any value allowed.
    pub const fn new(get: fn(&Settings) -> T, set: fn(&mut Settings, T)) -> Choice<T> {
        Choice { get, set, texts: Texts::Names, otherwise: None, is_allowed: |_| true }
    }

    pub const fn texts(self, texts: Texts<T>) -> Choice<T> {
        Choice { texts, ..self }
    }

    pub const fn otherwise(self, value: T) -> Choice<T> {
        Choice { otherwise: Some(value), ..self }
    }

    pub const fn allowing(self, is_allowed: fn(T) -> bool) -> Choice<T> {
        Choice { is_allowed, ..self }
    }

    fn at(value: Value) -> Option<T> {
        let Value::Choice(at) = value else { return None };
        T::VALUES.get(at).copied()
    }

    /// The sample number in `settings`' marks once `value` is chosen.
    fn written(&self, mut settings: Settings, value: T) -> String {
        (self.set)(&mut settings, value);
        sample_number(settings.locale())
    }
}

impl<T: Listed> Field for Choice<T> {
    fn kind(&self) -> Kind {
        Kind::Choice
    }

    fn value(&self, settings: &Settings) -> Value {
        Value::Choice(place((self.get)(settings)))
    }

    fn set(&self, settings: &mut Settings, value: Value) {
        if let Some(value) = Self::at(value) {
            (self.set)(settings, value);
        }
    }

    fn read(&self, word: &str) -> Option<Value> {
        let named = T::named(word).filter(|value| (self.is_allowed)(*value));
        named.or(self.otherwise).map(|value| Value::Choice(place(value)))
    }

    fn word(&self, value: Value) -> Cow<'static, str> {
        Cow::Borrowed(Self::at(value).map_or_default(T::name))
    }

    fn offer(&self, settings: &Settings, default: &Settings) -> Offer<Value> {
        let values = (0..T::VALUES.len()).map(Value::Choice).collect();
        Offer::listed(values, &self.value(settings), &self.value(default))
    }

    fn text(&self, value: Value, spot: Spot, locale: Locale) -> String {
        let Some(value) = Self::at(value) else { return String::new() };
        let language = locale.language;
        match (&self.texts, spot.as_card()) {
            (Texts::Sampled(_), Spot::Card { .. }) => sample_number(locale),
            (Texts::Sampled(spelled), _) => match spelled(value) {
                Some(spelled) => language.text(spelled.at(spot)).to_string(),
                None => self.written(Settings { language, ..Settings::default() }, value),
            },
            (Texts::Labels(spelled), _) => language.text(spelled(value).at(spot)).to_string(),
            (Texts::Formats(sample), Spot::Card { now }) => sample(now, value, language),
            (Texts::Names | Texts::Formats(_), _) => value.name().to_string(),
            (Texts::Own(name), _) => name(value).to_string(),
            (Texts::Megabytes(megabytes), card) => sized(megabytes(value), card, locale),
            (Texts::Hundredths(hundredths), card) => timed(hundredths(value), card, locale),
            (Texts::Minutes(minutes), card) => minuted(minutes(value), card, locale),
        }
    }

    /// Labelled options write their sample beside the label.
    fn sample(&self, settings: &Settings, value: Value) -> Option<String> {
        let (Texts::Sampled(spelled), Some(value)) = (&self.texts, Self::at(value)) else { return None };
        spelled(value).map(|_| self.written(*settings, value))
    }
}

/// The number a card writes in `locale`'s marks.
fn sample_number(locale: Locale) -> String {
    locale.marks.number(SAMPLE_NUMBER, SAMPLE_PLACES)
}

/// Megabytes, or even gigabytes, in whole units; zero is off.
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
fn minuted(minutes: u32, spot: Spot, locale: Locale) -> String {
    match spot {
        Spot::Row => locale.language.fill(Label::UnitMinutes, &[&locale.marks.count(u64::from(minutes))]),
        _ => locale.counted(Label::SettingPreviewMinutes, minutes as usize),
    }
}

/// A number offered from a list.
pub(super) struct Number<T: 'static> {
    pub get: fn(&Settings) -> Option<T>,
    pub set: fn(&mut Settings, Option<T>),
    /// What the list offers besides the value in use.
    pub offered: &'static [T],
    /// Whether the file may hold it.
    pub is_allowed: fn(T) -> bool,
    /// A bad number unsets it.
    pub is_optional: bool,
}

impl<T> Field for Number<T>
where
    T: Copy + Ord + Sync + FromStr + Into<i64> + TryFrom<i64> + 'static,
{
    fn kind(&self) -> Kind {
        Kind::Number
    }

    fn value(&self, settings: &Settings) -> Value {
        Value::Number((self.get)(settings).map(Into::into))
    }

    fn set(&self, settings: &mut Settings, value: Value) {
        if let Value::Number(number) = value {
            (self.set)(settings, number.and_then(|number| T::try_from(number).ok()));
        }
    }

    fn read(&self, word: &str) -> Option<Value> {
        let number = word.parse().ok().filter(|number| (self.is_allowed)(*number));
        (number.is_some() || self.is_optional).then(|| Value::Number(number.map(Into::into)))
    }

    fn word(&self, value: Value) -> Cow<'static, str> {
        let Value::Number(number) = value else { return Cow::Borrowed("") };
        Cow::Owned(number.map_or_default(|number| number.to_string()))
    }

    fn offer(&self, settings: &Settings, default: &Settings) -> Offer<Value> {
        let offer = Offer::sorted(self.offered, (self.get)(settings), (self.get)(default));
        offer.map(|number| Value::Number(Some(number.into())))
    }

    fn text(&self, value: Value, _: Spot, _: Locale) -> String {
        self.word(value).into_owned()
    }
}

/// A folder on the card, typed in.
pub(super) struct FolderPath {
    pub get: fn(&Settings) -> Folder,
    pub set: fn(&mut Settings, Folder),
}

impl Field for FolderPath {
    fn kind(&self) -> Kind {
        Kind::Folder
    }

    fn value(&self, settings: &Settings) -> Value {
        Value::Folder((self.get)(settings))
    }

    fn set(&self, settings: &mut Settings, value: Value) {
        if let Value::Folder(folder) = value {
            (self.set)(settings, folder);
        }
    }

    fn read(&self, word: &str) -> Option<Value> {
        Folder::parse(word).ok().map(Value::Folder)
    }

    fn word(&self, value: Value) -> Cow<'static, str> {
        let Value::Folder(folder) = value else { return Cow::Borrowed("") };
        Cow::Owned(folder.as_str().to_string())
    }

    fn offer(&self, _: &Settings, _: &Settings) -> Offer<Value> {
        Offer::default()
    }

    fn text(&self, value: Value, _: Spot, _: Locale) -> String {
        self.word(value).into_owned()
    }
}
