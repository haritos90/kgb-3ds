//! Secrets: the NAND PIN and the app password.

use std::borrow::Cow;
use std::io;

use lang::Locale;

use super::{Field, Kind, Offer, Settings, Spot, Value};
use crate::config::{AppPassword, Pin};

/// Six digits, made anew by its row.
pub(in crate::config) struct PinCode {
    pub get: fn(&Settings) -> Option<Pin>,
    pub set: fn(&mut Settings, Option<Pin>),
}

impl Field for PinCode {
    fn kind(&self) -> Kind {
        Kind::Pin
    }

    fn value(&self, settings: &Settings) -> Value {
        Value::Pin((self.get)(settings))
    }

    fn set(&self, settings: &mut Settings, value: Value) {
        if let Value::Pin(pin) = value {
            (self.set)(settings, pin);
        }
    }

    fn read(&self, word: &str) -> Option<Value> {
        Pin::parse(word).map(|pin| Value::Pin(Some(pin)))
    }

    fn word(&self, value: Value) -> Cow<'static, str> {
        let Value::Pin(pin) = value else { return Cow::Borrowed("") };
        Cow::Owned(pin.map_or_default(|pin| pin.to_string()))
    }

    fn offer(&self, _: &Settings, _: &Settings) -> Offer<Value> {
        Offer::default()
    }

    /// The card splits the digits in two.
    fn text(&self, value: Value, spot: Spot, _: Locale) -> String {
        match (value, spot.as_card()) {
            (Value::Pin(Some(pin)), Spot::Card { .. }) => pin.spaced(),
            _ => self.word(value).into_owned(),
        }
    }

    fn renew(
        &self,
        settings: &mut Settings,
        besides: &[Pin],
        random: &mut dyn FnMut(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        let taken: Vec<Pin> =
            [(self.get)(settings), settings.retired_pin].into_iter().flatten().chain(besides.iter().copied()).collect();
        (self.set)(settings, Some(Pin::new_besides(&taken, random)?));
        Ok(())
    }
}

/// The app password: only its card shows it.
pub(in crate::config) struct PasswordCode {
    pub get: fn(&Settings) -> Option<AppPassword>,
    pub set: fn(&mut Settings, Option<AppPassword>),
}

impl Field for PasswordCode {
    fn kind(&self) -> Kind {
        Kind::Password
    }

    fn value(&self, settings: &Settings) -> Value {
        Value::Password((self.get)(settings))
    }

    fn set(&self, settings: &mut Settings, value: Value) {
        if let Value::Password(password) = value {
            (self.set)(settings, password);
        }
    }

    fn read(&self, word: &str) -> Option<Value> {
        AppPassword::parse(word).map(|password| Value::Password(Some(password)))
    }

    fn word(&self, value: Value) -> Cow<'static, str> {
        let Value::Password(password) = value else { return Cow::Borrowed("") };
        Cow::Owned(password.map_or_default(|password| password.word().to_string()))
    }

    fn offer(&self, _: &Settings, _: &Settings) -> Offer<Value> {
        Offer::default()
    }

    /// Rows and lists may be watched: only cards show it.
    fn text(&self, value: Value, spot: Spot, _: Locale) -> String {
        match (value, spot.as_card()) {
            (Value::Password(Some(password)), Spot::Card { .. }) => password.to_string(),
            _ => String::new(),
        }
    }

    fn renew(
        &self,
        settings: &mut Settings,
        _besides: &[Pin],
        random: &mut dyn FnMut(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        (self.set)(settings, Some(AppPassword::new(random)?));
        Ok(())
    }
}
