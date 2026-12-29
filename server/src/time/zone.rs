//! Time zones: places with an offset and summer-time rule.

use std::borrow::Cow;

use lang::Label;

use super::{Civil, DAY_SECONDS};

/// Time zones run from UTC-12:00 to UTC+14:00 in 15-minute steps.
pub const ZONE_STEP_MINUTES: i16 = 15;
pub const ZONE_WEST_MINUTES: i16 = -720;
pub const ZONE_EAST_MINUTES: i16 = 840;
/// Offsets real zones use, summer time included, west first.
pub const OFFSETS: [i16; 40] = [
    -720, -660, -600, -570, -540, -480, -420, -360, -300, -240, -210, -180, -150, -120, -60, 0, 60, 120, 180, 210, 240,
    270, 300, 330, 345, 360, 390, 420, 480, 525, 540, 570, 600, 630, 660, 720, 765, 780, 825, 840,
];

/// Summer time moves the clock this far.
const SUMMER_MINUTES: i16 = 60;
const MINUTE_SECONDS: i64 = 60;
const HOUR_MINUTES: i64 = 60;
const WEEK_DAYS: i64 = 7;
/// 1970-01-01 fell on a Thursday, four days after a Sunday.
const EPOCH_WEEKDAY: i64 = 4;
/// What a plain offset's file word starts with.
const OFFSET_WORD: &str = "utc";

/// Whether `minutes` is an offset a zone may hold.
pub fn is_offset(minutes: i64) -> bool {
    let range = i64::from(ZONE_WEST_MINUTES)..=i64::from(ZONE_EAST_MINUTES);
    range.contains(&minutes) && minutes % i64::from(ZONE_STEP_MINUTES) == 0
}

/// When a place keeps summer time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Always its standard offset.
    None,
    /// Last Sunday of March to last of October.
    Europe,
    /// Second Sunday of March to first of November.
    NorthAmerica,
    /// First Sunday of October to first of April.
    SouthEastAustralia,
    /// Last Sunday of September to first of April.
    NewZealand,
}

/// Which Sunday of its month a changeover falls on.
#[derive(Clone, Copy)]
enum Sunday {
    First,
    Second,
    Last,
}

/// The clock a changeover is told by.
#[derive(Clone, Copy)]
enum Clock {
    Utc,
    /// The place's clock outside summer time.
    Standard,
}

/// A month's Sunday, and the minute of it.
#[derive(Clone, Copy)]
struct Change {
    month: i64,
    sunday: Sunday,
    minute: i64,
    clock: Clock,
}

impl Change {
    /// Seconds since 1970 in `year` for a place at `standard`.
    fn at(self, year: i64, standard: i16) -> i64 {
        let first = first_sunday(year, self.month);
        let day = match self.sunday {
            Sunday::First => first,
            Sunday::Second => first + WEEK_DAYS,
            Sunday::Last => {
                let (later, month) = if self.month == 12 { (year + 1, 1) } else { (year, self.month + 1) };
                first_sunday(later, month) - WEEK_DAYS
            }
        };
        let seconds = day * DAY_SECONDS as i64 + self.minute * MINUTE_SECONDS;
        match self.clock {
            Clock::Utc => seconds,
            Clock::Standard => seconds - i64::from(standard) * MINUTE_SECONDS,
        }
    }
}

/// Days since 1970 of the first Sunday of a month.
fn first_sunday(year: i64, month: i64) -> i64 {
    let days = Civil { year, month, day: 1 }.days();
    days + (WEEK_DAYS - (days + EPOCH_WEEKDAY).rem_euclid(WEEK_DAYS)) % WEEK_DAYS
}

const fn at_hour(hour: i64) -> i64 {
    hour * HOUR_MINUTES
}

impl Rule {
    /// The changeovers into and out of summer time.
    fn changes(self) -> Option<(Change, Change)> {
        let change = |month, sunday, hour, clock| Change { month, sunday, minute: at_hour(hour), clock };
        match self {
            Rule::None => None,
            Rule::Europe => Some((change(3, Sunday::Last, 1, Clock::Utc), change(10, Sunday::Last, 1, Clock::Utc))),
            // 02:00 summer time is 01:00 standard time.
            Rule::NorthAmerica => {
                Some((change(3, Sunday::Second, 2, Clock::Standard), change(11, Sunday::First, 1, Clock::Standard)))
            }
            // 03:00 summer time is 02:00 standard time.
            Rule::SouthEastAustralia => {
                Some((change(10, Sunday::First, 2, Clock::Standard), change(4, Sunday::First, 2, Clock::Standard)))
            }
            Rule::NewZealand => {
                Some((change(9, Sunday::Last, 2, Clock::Standard), change(4, Sunday::First, 2, Clock::Standard)))
            }
        }
    }

    /// Whether summer time holds at `utc` for `standard` minutes.
    pub fn is_summer(self, standard: i16, utc: u64) -> bool {
        let Some((start, end)) = self.changes() else { return false };
        let year = Civil::of(utc).year;
        let (start, end, now) = (start.at(year, standard), end.at(year, standard), utc as i64);
        // South of the equator summer time spans New Year.
        if start < end { (start..end).contains(&now) } else { now < end || now >= start }
    }
}

/// A named place.
#[derive(Debug, PartialEq, Eq)]
pub struct Place {
    /// Its word in the settings file.
    pub key: &'static str,
    pub name: Label,
    /// Minutes from UTC outside summer time.
    pub standard: i16,
    pub rule: Rule,
}

const fn place(key: &'static str, name: Label, standard: i16, rule: Rule) -> Place {
    Place { key, name, standard, rule }
}

impl Place {
    /// Its offset in minutes at `utc`, seconds since 1970.
    pub fn offset_at(&self, utc: u64) -> i16 {
        if self.rule.is_summer(self.standard, utc) { self.standard + SUMMER_MINUTES } else { self.standard }
    }
}

/// The places, west to east.
pub static PLACES: [Place; 39] = [
    place("honolulu", Label::ZoneHonolulu, -600, Rule::None),
    place("anchorage", Label::ZoneAnchorage, -540, Rule::NorthAmerica),
    place("los_angeles", Label::ZoneLosAngeles, -480, Rule::NorthAmerica),
    place("phoenix", Label::ZonePhoenix, -420, Rule::None),
    place("denver", Label::ZoneDenver, -420, Rule::NorthAmerica),
    place("mexico_city", Label::ZoneMexicoCity, -360, Rule::None),
    place("chicago", Label::ZoneChicago, -360, Rule::NorthAmerica),
    place("bogota", Label::ZoneBogota, -300, Rule::None),
    place("new_york", Label::ZoneNewYork, -300, Rule::NorthAmerica),
    place("halifax", Label::ZoneHalifax, -240, Rule::NorthAmerica),
    place("st_johns", Label::ZoneStJohns, -210, Rule::NorthAmerica),
    place("sao_paulo", Label::ZoneSaoPaulo, -180, Rule::None),
    place("reykjavik", Label::ZoneReykjavik, 0, Rule::None),
    place("london", Label::ZoneLondon, 0, Rule::Europe),
    place("lagos", Label::ZoneLagos, 60, Rule::None),
    place("berlin", Label::ZoneBerlin, 60, Rule::Europe),
    place("paris", Label::ZoneParis, 60, Rule::Europe),
    place("madrid", Label::ZoneMadrid, 60, Rule::Europe),
    place("athens", Label::ZoneAthens, 120, Rule::Europe),
    place("johannesburg", Label::ZoneJohannesburg, 120, Rule::None),
    place("moscow", Label::ZoneMoscow, 180, Rule::None),
    place("istanbul", Label::ZoneIstanbul, 180, Rule::None),
    place("tehran", Label::ZoneTehran, 210, Rule::None),
    place("dubai", Label::ZoneDubai, 240, Rule::None),
    place("karachi", Label::ZoneKarachi, 300, Rule::None),
    place("mumbai", Label::ZoneMumbai, 330, Rule::None),
    place("kathmandu", Label::ZoneKathmandu, 345, Rule::None),
    place("bangkok", Label::ZoneBangkok, 420, Rule::None),
    place("beijing", Label::ZoneBeijing, 480, Rule::None),
    place("singapore", Label::ZoneSingapore, 480, Rule::None),
    place("perth", Label::ZonePerth, 480, Rule::None),
    place("tokyo", Label::ZoneTokyo, 540, Rule::None),
    place("seoul", Label::ZoneSeoul, 540, Rule::None),
    place("adelaide", Label::ZoneAdelaide, 570, Rule::SouthEastAustralia),
    place("darwin", Label::ZoneDarwin, 570, Rule::None),
    place("brisbane", Label::ZoneBrisbane, 600, Rule::None),
    place("sydney", Label::ZoneSydney, 600, Rule::SouthEastAustralia),
    place("melbourne", Label::ZoneMelbourne, 600, Rule::SouthEastAustralia),
    place("auckland", Label::ZoneAuckland, 720, Rule::NewZealand),
];

/// A named place, or a plain offset that never changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zone {
    /// Minutes from UTC, one of `OFFSETS` or another quarter hour.
    Offset(i16),
    /// A place's position in `PLACES`.
    Place(u8),
}

impl Zone {
    /// The place it names; a plain offset names none.
    pub fn place(self) -> Option<&'static Place> {
        match self {
            Zone::Offset(_) => None,
            Zone::Place(at) => PLACES.get(usize::from(at)),
        }
    }

    /// Its offset in minutes at `utc`, seconds since 1970.
    pub fn offset_at(self, utc: u64) -> i16 {
        match (self, self.place()) {
            (_, Some(place)) => place.offset_at(utc),
            (Zone::Offset(minutes), None) => minutes,
            (Zone::Place(_), None) => 0,
        }
    }

    /// The label naming a place; a plain offset has none.
    pub fn name(self) -> Option<Label> {
        self.place().map(|place| place.name)
    }

    /// Its word in the settings file.
    pub fn word(self) -> Cow<'static, str> {
        if let Some(place) = self.place() {
            return Cow::Borrowed(place.key);
        }
        let Zone::Offset(minutes) = self else { return Cow::Borrowed("") };
        let (sign, all) = (if minutes < 0 { '-' } else { '+' }, minutes.unsigned_abs());
        Cow::Owned(format!("{OFFSET_WORD}{sign}{:02}:{:02}", all / 60, all % 60))
    }

    /// The zone a file word names.
    pub fn parse(word: &str) -> Option<Zone> {
        if let Some(at) = PLACES.iter().position(|place| place.key == word) {
            return u8::try_from(at).ok().map(Zone::Place);
        }
        let rest = word.strip_prefix(OFFSET_WORD)?;
        let (sign, clock) = (rest.chars().next()?, rest.get(1..)?);
        let (hours, minutes) = clock.split_once(':')?;
        let is_digits = |part: &str| part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit());
        if !is_digits(hours) || !is_digits(minutes) {
            return None;
        }
        let all = hours.parse::<i64>().ok()? * HOUR_MINUTES + minutes.parse::<i64>().ok()?;
        let signed = match sign {
            '+' => all,
            '-' if all > 0 => -all,
            _ => return None,
        };
        is_offset(signed).then_some(Zone::Offset(signed as i16))
    }

    /// Places, uncovered plain offsets and `extra`, by offset at `utc`.
    #[optimize(size)]
    pub fn listed(extra: &[Zone], utc: u64) -> Vec<Zone> {
        let mut zones = Vec::with_capacity(PLACES.len() + OFFSETS.len() + extra.len());
        for at in 0..PLACES.len() {
            if let Ok(index) = u8::try_from(at) {
                zones.push(Zone::Place(index));
            }
        }
        for &minutes in &OFFSETS {
            if !PLACES.iter().any(|place| place.rule == Rule::None && place.standard == minutes) {
                zones.push(Zone::Offset(minutes));
            }
        }
        for zone in extra {
            if !zones.contains(zone) {
                zones.push(*zone);
            }
        }
        for i in 1..zones.len() {
            let mut at = i;
            while at > 0 && zones[at - 1].offset_at(utc) > zones[at].offset_at(utc) {
                zones.swap(at - 1, at);
                at -= 1;
            }
        }
        zones
    }
}

#[cfg(test)]
mod tests;
