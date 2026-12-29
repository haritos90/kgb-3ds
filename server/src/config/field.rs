//! Setting kinds: how values read, write, list and show.

use std::borrow::Cow;
use std::io;
use std::str::FromStr;

use lang::{Label, Locale};

use super::Folder;
use super::{AppPassword, Offer, Pin, Settings};
use crate::time::Zone;

mod secret;
pub(super) mod told;

pub(super) use secret::{PasswordCode, PinCode};
use told::{Allow, Any, Names, Only, TextKind};

/// Words read as on; the first is written.
const ON_WORDS: [&str; 4] = ["on", "true", "1", "yes"];
/// Words read as off; the first is written.
const OFF_WORDS: [&str; 4] = ["off", "false", "0", "no"];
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
    /// Makes a new value; only the app password has one.
    fn renew(&self, _settings: &mut Settings, _random: &mut dyn FnMut(&mut [u8]) -> io::Result<()>) -> io::Result<()> {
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

    #[optimize(size)]
    fn read(&self, word: &str) -> Option<Value> {
        let on = ON_WORDS.contains(&word).then_some(true);
        on.or_else(|| OFF_WORDS.contains(&word).then_some(false)).map(Value::Switch)
    }

    #[optimize(size)]
    fn word(&self, value: Value) -> Cow<'static, str> {
        Cow::Borrowed(if is_on(value) { ON_WORDS[0] } else { OFF_WORDS[0] })
    }

    /// The default first.
    #[optimize(size)]
    fn offer(&self, settings: &Settings, default: &Settings) -> Offer<Value> {
        let first = (self.get)(default);
        let current = (self.get)(settings);
        Offer::listed(vec![Value::Switch(first), Value::Switch(!first)], &Value::Switch(current), &Value::Switch(first))
    }

    #[optimize(size)]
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

/// One value of a list.
#[repr(C)]
pub(super) struct Choice<T: 'static, M = Names, A = Any> {
    /// What an unknown word reads as; none skips it.
    pub otherwise: Option<T>,
    pub get: fn(&Settings) -> T,
    pub set: fn(&mut Settings, T),
    pub texts: M,
    pub allow: A,
}

impl<T: Listed> Choice<T, Names, Any> {
    /// Named by its words, any value allowed.
    pub const fn new(get: fn(&Settings) -> T, set: fn(&mut Settings, T)) -> Choice<T, Names, Any> {
        Choice { get, set, texts: Names, otherwise: None, allow: Any }
    }
}

impl<T: Listed, M: Copy, A: Copy> Choice<T, M, A> {
    pub const fn texts<Next: TextKind<T>>(self, texts: Next) -> Choice<T, Next, A> {
        Choice { get: self.get, set: self.set, texts, otherwise: self.otherwise, allow: self.allow }
    }

    pub const fn otherwise(self, value: T) -> Choice<T, M, A> {
        Choice { otherwise: Some(value), ..self }
    }

    pub const fn allowing(self, is_allowed: fn(T) -> bool) -> Choice<T, M, Only<T>> {
        Choice { get: self.get, set: self.set, texts: self.texts, otherwise: self.otherwise, allow: Only(is_allowed) }
    }

    fn at(value: Value) -> Option<T> {
        let Value::Choice(at) = value else { return None };
        T::VALUES.get(at).copied()
    }
}

impl<T: Listed, M: TextKind<T>, A: Allow<T>> Field for Choice<T, M, A> {
    fn kind(&self) -> Kind {
        Kind::Choice
    }

    #[optimize(size)]
    fn value(&self, settings: &Settings) -> Value {
        Value::Choice(place((self.get)(settings)))
    }

    #[optimize(size)]
    fn set(&self, settings: &mut Settings, value: Value) {
        if let Some(value) = Self::at(value) {
            (self.set)(settings, value);
        }
    }

    #[optimize(size)]
    fn read(&self, word: &str) -> Option<Value> {
        let named = T::named(word).filter(|value| self.allow.allows(*value));
        named.or(self.otherwise).map(|value| Value::Choice(place(value)))
    }

    #[optimize(size)]
    fn word(&self, value: Value) -> Cow<'static, str> {
        Cow::Borrowed(Self::at(value).map_or_default(T::name))
    }

    #[optimize(size)]
    fn offer(&self, settings: &Settings, default: &Settings) -> Offer<Value> {
        offer_choices(T::VALUES.len(), place((self.get)(settings)), place((self.get)(default)))
    }

    #[optimize(size)]
    fn text(&self, value: Value, spot: Spot, locale: Locale) -> String {
        match Self::at(value) {
            Some(value) => self.texts.text(value, spot, locale, self.set),
            None => String::new(),
        }
    }

    /// Labelled options write their sample beside the label.
    #[optimize(size)]
    fn sample(&self, settings: &Settings, value: Value) -> Option<String> {
        self.texts.sample(settings, Self::at(value)?, self.set)
    }
}

/// Shared offer builder for every listed choice.
#[inline(never)]
#[optimize(size)]
fn offer_choices(len: usize, current: usize, default: usize) -> Offer<Value> {
    let values = (0..len).map(Value::Choice).collect();
    Offer { values, selected: (current < len).then_some(current), default: (default < len).then_some(default) }
}

/// Shared sorted offer builder for every number setting.
#[inline(never)]
#[optimize(size)]
fn offer_numbers(offered: &[i64], current: Option<i64>, default: Option<i64>) -> Offer<Value> {
    Offer::sorted(offered, current, default).map(|number| Value::Number(Some(number)))
}

/// Number value formatted as a settings file word.
#[inline(never)]
#[optimize(size)]
fn number_word(value: Value) -> Cow<'static, str> {
    let Value::Number(number) = value else { return Cow::Borrowed("") };
    Cow::Owned(number.map_or_default(|number| number.to_string()))
}

/// A number offered from a list.
#[repr(C)]
pub(super) struct Number<T: 'static> {
    /// What the list offers besides the value in use.
    pub offered: &'static [T],
    pub get: fn(&Settings) -> Option<T>,
    pub set: fn(&mut Settings, Option<T>),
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

    #[optimize(size)]
    fn value(&self, settings: &Settings) -> Value {
        Value::Number((self.get)(settings).map(Into::into))
    }

    #[optimize(size)]
    fn set(&self, settings: &mut Settings, value: Value) {
        if let Value::Number(number) = value {
            (self.set)(settings, number.and_then(|number| T::try_from(number).ok()));
        }
    }

    #[optimize(size)]
    fn read(&self, word: &str) -> Option<Value> {
        let number = word.parse().ok().filter(|number| (self.is_allowed)(*number));
        (number.is_some() || self.is_optional).then(|| Value::Number(number.map(Into::into)))
    }

    #[optimize(size)]
    fn word(&self, value: Value) -> Cow<'static, str> {
        number_word(value)
    }

    #[optimize(size)]
    fn offer(&self, settings: &Settings, default: &Settings) -> Offer<Value> {
        let offered: Vec<i64> = self.offered.iter().copied().map(Into::into).collect();
        offer_numbers(&offered, (self.get)(settings).map(Into::into), (self.get)(default).map(Into::into))
    }

    #[optimize(size)]
    fn text(&self, value: Value, _: Spot, _: Locale) -> String {
        number_word(value).into_owned()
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
