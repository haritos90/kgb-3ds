//! The time zone setting and the Clocks page's list.

use std::borrow::Cow;

use lang::Locale;

use super::field::{Field, Kind, Spot, Value};
use super::{Offer, Settings};
use crate::time::Zone;

/// A place's key or a plain offset, as `utc+01:00`.
pub(super) struct ZoneSetting;

impl Field for ZoneSetting {
    fn kind(&self) -> Kind {
        Kind::Zone
    }

    fn value(&self, settings: &Settings) -> Value {
        Value::Zone(settings.zone)
    }

    fn set(&self, settings: &mut Settings, value: Value) {
        if let Value::Zone(zone) = value {
            settings.zone = zone;
        }
    }

    fn read(&self, word: &str) -> Option<Value> {
        Zone::parse(word).map(|zone| Value::Zone(Some(zone)))
    }

    fn word(&self, value: Value) -> Cow<'static, str> {
        match value {
            Value::Zone(Some(zone)) => zone.word(),
            _ => Cow::Borrowed(""),
        }
    }

    /// The Clocks page lists its own.
    fn offer(&self, _: &Settings, _: &Settings) -> Offer<Value> {
        Offer::default()
    }

    fn text(&self, value: Value, _: Spot, _: Locale) -> String {
        self.word(value).into_owned()
    }
}

/// Every zone as of `utc`, the set and default marked.
pub fn zone_offer(current: Option<Zone>, default: Option<Zone>, utc: u64) -> Offer<Zone> {
    let extra: Vec<Zone> = current.into_iter().chain(default).collect();
    let values = Zone::listed(&extra, utc);
    let place = |wanted: Option<Zone>| wanted.and_then(|wanted| values.iter().position(|zone| *zone == wanted));
    Offer { selected: place(current), default: place(default), values }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::{Formats, OFFSETS, Zone};

    fn parse(text: &str) -> Settings {
        Settings::parse(text, Formats::default())
    }

    fn serialize(settings: &Settings) -> String {
        settings.serialize(Formats::default())
    }

    #[test]
    fn the_offer_marks_the_zone_in_use_and_the_default() {
        let berlin = Zone::parse("berlin");
        let offer = zone_offer(berlin, Some(Zone::Offset(60)), 1_800_000_000);
        assert_eq!(offer.selected.map(|at| offer.values[at]), berlin);
        assert_eq!(offer.default.map(|at| offer.values[at]), Some(Zone::Offset(60)));
        assert_eq!(offer.opening(), offer.selected.unwrap());
        let none = zone_offer(None, None, 1_800_000_000);
        assert_eq!((none.selected, none.default, none.opening()), (None, None, 0));
        assert!(OFFSETS.len() < none.values.len());
    }

    #[test]
    fn the_time_zone_reads_back_and_drops_what_is_not_a_zone() {
        assert_eq!(parse("zone=berlin").zone, Zone::parse("berlin"));
        assert_eq!(parse(" zone = new_york ").zone, Zone::parse("new_york"));
        assert_eq!(parse("zone=utc+01:00").zone, Some(Zone::Offset(60)));
        assert_eq!(parse("zone=utc-03:30").zone, Some(Zone::Offset(-210)));
        let bad =
            ["zone=61", "zone=Berlin", "zone=utc+15:00", "zone=utc-13:00", "zone=utc+01:07", "zone=", "zone=one", ""];
        for text in bad {
            assert_eq!(parse(text).zone, None, "{text:?}");
        }
        let berlin = Settings { zone: Zone::parse("berlin"), ..Settings::default() };
        assert!(serialize(&berlin).ends_with("zone=berlin\n"));
        let plain = Settings { zone: Some(Zone::Offset(840)), ..Settings::default() };
        assert!(serialize(&plain).ends_with("zone=utc+14:00\n"));
        assert!(!serialize(&Settings::default()).contains("zone"));
    }

    #[test]
    fn every_stored_offset_carries_over_to_a_place_without_summer_time() {
        let utc = [1_767_225_600, 1_782_864_000];
        for minutes in OFFSETS.into_iter().chain([-15, 15, -705, 825]) {
            let settings = parse(&format!("utc_offset={minutes}\n"));
            let zone = settings.zone.unwrap_or_else(|| panic!("{minutes} was dropped"));
            assert_eq!(zone, Zone::Offset(minutes));
            assert!(utc.iter().all(|moment| zone.offset_at(*moment) == minutes), "{minutes}");
            // Saved again, the file holds the zone alone.
            let saved = serialize(&settings);
            assert!(saved.ends_with(&format!("zone={}\n", zone.word())) && !saved.contains("utc_offset"), "{saved}");
            assert_eq!(parse(&saved), settings);
        }
        // A zone written after the old key wins over it.
        assert_eq!(parse("utc_offset=60\nzone=london\n").zone, Zone::parse("london"));
    }
}
