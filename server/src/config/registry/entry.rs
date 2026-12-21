//! A setting's entry: key, field, page row, saving rule.

use std::borrow::Cow;
use std::io;

use lang::{Label, Locale};

use crate::config::field::{Field, Kind, Spot, Value};
use crate::config::{Check, Offer, Pin, Settings};

/// The Settings page's groups, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Display,
    Access,
    Server,
    /// What a running server takes only as it restarts.
    Restart,
    Console,
    System,
    Screenshots,
    Music,
    Debug,
}

impl Group {
    pub(super) const COUNT: usize = 9;

    pub fn label(self) -> Label {
        match self {
            Group::Access => Label::SettingGroupAccess,
            Group::Server => Label::SettingGroupServer,
            Group::Restart => Label::SettingGroupRestart,
            Group::Console => Label::SettingGroupConsole,
            Group::Display => Label::SettingGroupDisplay,
            Group::System => Label::SettingGroupSystem,
            Group::Screenshots => Label::SettingGroupScreenshots,
            Group::Music => Label::SettingGroupMusic,
            Group::Debug => Label::SettingGroupDebug,
        }
    }
}

/// A setting's row on the Settings page.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub group: Group,
    pub label: Label,
    /// The card names the default.
    pub names_default: bool,
    /// The card names when this check last ran.
    pub last_run: Option<Check>,
    /// Sentences of help on the card, under the value.
    pub notes: &'static [Label],
}

impl Row {
    pub(super) const fn new(group: Group, label: Label) -> Row {
        Row { group, label, names_default: false, last_run: None, notes: &[] }
    }

    pub(super) const fn naming_default(self) -> Row {
        Row { names_default: true, ..self }
    }

    pub(super) const fn naming_last_run(self, check: Check) -> Row {
        Row { last_run: Some(check), ..self }
    }

    pub(super) const fn noting(self, notes: &'static [Label]) -> Row {
        Row { notes, ..self }
    }
}

/// When the settings file holds a setting.
#[derive(Clone, Copy, Debug)]
pub enum Saved {
    Always,
    /// Left out while at its default.
    UnlessDefault,
    /// Held only while this says it was chosen.
    While(fn(&Settings) -> bool),
    /// An older key, read until the next save.
    Never,
}

/// One setting.
pub struct Entry {
    /// Its key in the settings file and in `/:api/info`.
    pub key: &'static str,
    pub(super) field: &'static dyn Field,
    /// Its row on the Settings page; none while hidden.
    pub row: Option<Row>,
    pub saved: Saved,
    /// `/:api/info` reports it.
    pub is_reported: bool,
    /// The switch, by key, that must be on first.
    pub(super) needs: Option<&'static str>,
    /// Only a New 3DS offers another value.
    pub needs_new_3ds: bool,
    /// Turning it on asks first.
    pub asks_first: bool,
}

impl Entry {
    pub(super) const fn new(key: &'static str, field: &'static dyn Field) -> Entry {
        let (needs, needs_new_3ds, asks_first) = (None, false, false);
        Entry { key, field, row: None, saved: Saved::Always, is_reported: false, needs, needs_new_3ds, asks_first }
    }

    pub(super) const fn shown(self, row: Row) -> Entry {
        Entry { row: Some(row), ..self }
    }

    /// Shown only while `is_shown` holds.
    pub(super) const fn shown_if(self, is_shown: bool, row: Row) -> Entry {
        Entry { row: if is_shown { Some(row) } else { None }, ..self }
    }

    pub(super) const fn saved(self, saved: Saved) -> Entry {
        Entry { saved, ..self }
    }

    pub(super) const fn reported(self) -> Entry {
        Entry { is_reported: true, ..self }
    }

    /// Acts only while the switch `key` is on.
    pub(super) const fn needing(self, key: &'static str) -> Entry {
        Entry { needs: Some(key), ..self }
    }

    /// Acts only on a New 3DS.
    pub(super) const fn needing_new_3ds(self) -> Entry {
        Entry { needs_new_3ds: true, ..self }
    }

    pub(super) const fn asking_first(self) -> Entry {
        Entry { asks_first: true, ..self }
    }

    /// The setting that must be on before its row acts.
    pub fn need(&self) -> Option<&'static Entry> {
        let key = self.needs?;
        super::ENTRIES.iter().find(|entry| entry.key == key)
    }

    /// Whether its row may act on `settings`.
    pub fn is_available(&self, settings: &Settings) -> bool {
        // New app password waits for the PIN too.
        self.need().is_none_or(|need| need.value(settings) == Value::Switch(true) && need.is_available(settings))
    }

    /// Whether its row may act on this console's model.
    pub fn suits(&self, is_new_3ds: bool) -> bool {
        is_new_3ds || !self.needs_new_3ds
    }

    pub fn kind(&self) -> Kind {
        self.field.kind()
    }

    pub fn value(&self, settings: &Settings) -> Value {
        self.field.value(settings)
    }

    /// Whether `after` holds another choice of it than `before`.
    pub fn differs(&self, before: &Settings, after: &Settings) -> bool {
        // Unchosen, its value only follows another setting.
        let follows = |settings: &Settings| matches!(self.saved, Saved::While(is_chosen) if !is_chosen(settings));
        self.value(before) != self.value(after) && !(follows(before) && follows(after))
    }

    pub fn set(&self, settings: &mut Settings, value: Value) {
        self.field.set(settings, value);
    }

    /// Its value's word in the settings file.
    pub fn word(&self, settings: &Settings) -> Cow<'static, str> {
        self.field.word(self.value(settings))
    }

    /// The values its pop-up list offers.
    pub fn offer(&self, settings: &Settings, default: &Settings) -> Offer<Value> {
        self.field.offer(settings, default)
    }

    pub fn text(&self, value: Value, spot: Spot, locale: Locale) -> String {
        self.field.text(value, spot, locale)
    }

    /// The card's text once `value` is chosen, for sampled lists.
    pub fn sample(&self, settings: &Settings, value: Value) -> Option<String> {
        self.field.sample(settings, value)
    }

    /// Makes a new secret besides `besides`; other kinds stay.
    pub fn renew(
        &self,
        settings: &mut Settings,
        besides: &[Pin],
        random: &mut dyn FnMut(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        self.field.renew(settings, besides, random)
    }

    pub(super) fn is_saved(&self, settings: &Settings, defaults: &Settings) -> bool {
        match self.saved {
            Saved::Always => true,
            Saved::UnlessDefault => self.value(settings) != self.value(defaults),
            Saved::While(is_chosen) => is_chosen(settings),
            Saved::Never => false,
        }
    }
}
