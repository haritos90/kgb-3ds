//! NAND PINs that programs may still send, once turned.

use std::fmt;
use std::net::IpAddr;

use super::Pin;
use crate::bytes::ShownIp;

/// How many are remembered.
const RETIRED_PINS: usize = 12;
/// How many of them one address may hold.
const MAX_AT_ADDRESS: usize = 3;
/// Between a PIN and its address, as saved.
const AT: char = ':';

/// A PIN, and where its program signed in, if known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retired {
    pub pin: Pin,
    pub ip: Option<IpAddr>,
}

impl From<Pin> for Retired {
    fn from(pin: Pin) -> Retired {
        Retired { pin, ip: None }
    }
}

/// As the settings file spells it: `246810:192.168.1.33`.
impl fmt::Display for Retired {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "{}", self.pin)?;
        self.ip.map_or(Ok(()), |ip| write!(formatter, "{AT}{}", ShownIp(ip)))
    }
}

impl Retired {
    pub fn parse(word: &str) -> Option<Retired> {
        let (pin, ip) = word.split_once(AT).unwrap_or((word, ""));
        Some(Retired { pin: Pin::parse(pin)?, ip: ip.parse().ok() })
    }
}

/// They open nothing: they are answered as expired, uncounted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RetiredPins([Option<Retired>; RETIRED_PINS]);

impl RetiredPins {
    /// The first of `pins` that fit, each once.
    pub fn first_of<T: Into<Retired>>(pins: impl IntoIterator<Item = T>) -> RetiredPins {
        let mut kept = RetiredPins::default();
        for retired in pins.into_iter().map(Into::into) {
            // One address signing in again and again fills no list.
            let is_full =
                retired.ip.is_some() && kept.iter().filter(|other| other.ip == retired.ip).count() >= MAX_AT_ADDRESS;
            if is_full || kept.pins().any(|pin| pin == retired.pin) {
                continue;
            }
            let Some(free) = kept.0.iter_mut().find(|place| place.is_none()) else { break };
            *free = Some(retired);
        }
        kept
    }

    pub fn iter(&self) -> impl Iterator<Item = Retired> {
        self.0.into_iter().flatten()
    }

    pub fn pins(&self) -> impl Iterator<Item = Pin> {
        self.iter().map(|retired| retired.pin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pins(numbers: impl IntoIterator<Item = u32>) -> impl Iterator<Item = Pin> {
        numbers.into_iter().map(|number| Pin::parse(&format!("{number:06}")).unwrap())
    }

    #[test]
    fn the_first_twelve_are_kept_each_once() {
        assert_eq!(RetiredPins::first_of(pins([])), RetiredPins::default());
        let kept = RetiredPins::first_of(pins([5, 7, 5]));
        assert!(kept.pins().eq(pins([5, 7])));
        let kept = RetiredPins::first_of(pins(0..20));
        assert!(kept.pins().eq(pins(0..12)));
    }

    #[test]
    fn one_address_holds_three_places_and_unknown_ones_any() {
        let at = |n: u8, numbers| pins(numbers).map(move |pin| Retired { pin, ip: Some([192, 168, 1, n].into()) });
        let kept = RetiredPins::first_of(at(33, 0..9).chain(at(34, 10..19)).chain(pins(20..29).map(Retired::from)));
        assert!(kept.pins().eq(pins((0..3).chain(10..13).chain(20..26))));
        // A PIN known already takes no place of its address.
        let kept = RetiredPins::first_of(at(33, 0..2).chain(at(33, 1..4)));
        assert!(kept.pins().eq(pins(0..3)));
    }

    #[test]
    fn each_is_read_as_it_was_saved() {
        for word in ["000005", "246810:192.168.1.33", "246810:fe80::1"] {
            assert_eq!(Retired::parse(word).unwrap().to_string(), word);
        }
        assert_eq!(Retired::parse("246810:somewhere").unwrap().to_string(), "246810", "its PIN stays");
        assert!(["", ":192.168.1.33", "24681:192.168.1.33"].iter().all(|word| Retired::parse(word).is_none()));
    }
}
