//! Clocks, network time and zones; times in ms since 2000.

pub mod ntp;
pub mod sntp;
#[cfg(test)]
mod tests;

use lang::{Label, Language};

use crate::state::Note;
use crate::time::{
    self, DateFormat, TimeFormat, Y2K_UNIX_SECONDS, ZONE_EAST_MINUTES, ZONE_STEP_MINUTES, ZONE_WEST_MINUTES, Zone,
};

pub const SECOND_MS: i64 = 1000;
const MINUTE_MS: i64 = 60 * SECOND_MS;
const HOUR_MS: i64 = 60 * MINUTE_MS;
/// The largest offset the editor's hours field holds.
pub const OFFSET_HOURS_MAX: u32 = 99_999;
/// The minus sign of offsets and zones.
const MINUS: char = '\u{2212}';

/// Both clocks at one moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    /// What HOME shows: the hardware clock plus the offset.
    pub system: i64,
    /// The clock in the power chip.
    pub hardware: i64,
    /// The user offset in effect.
    pub offset: i64,
}

impl Reading {
    /// Takes the stored offset when the clocks agree with it.
    pub fn new(system: i64, hardware: i64, stored: Option<i64>) -> Reading {
        let gap = system - hardware;
        // The hardware clock reads whole seconds only.
        let offset = stored.filter(|stored| (gap - stored).abs() < SECOND_MS).unwrap_or(gap);
        Reading { system, hardware: system - offset, offset }
    }

    /// The same clocks `milliseconds` later.
    pub fn after(self, milliseconds: i64) -> Reading {
        Reading { system: self.system + milliseconds, hardware: self.hardware + milliseconds, offset: self.offset }
    }
}

/// What the user asked the clocks to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// System time to network time; the offset changes.
    SystemKeepHardware,
    /// System time to network time; the hardware clock moves.
    SystemKeepOffset,
    /// Hardware clock to network time; the offset changes.
    HardwareKeepSystem,
    /// Hardware clock to network time; the system time moves.
    HardwareKeepOffset,
    /// The hardware clock takes the system time; offset 0.
    SyncToSystem,
    /// The system time takes the hardware clock; offset 0.
    SyncToHardware,
    /// A user offset typed in.
    Offset(i64),
}

impl Action {
    /// Whether it needs network time.
    pub fn needs_network(self) -> bool {
        matches!(
            self,
            Action::SystemKeepHardware
                | Action::SystemKeepOffset
                | Action::HardwareKeepSystem
                | Action::HardwareKeepOffset
        )
    }
}

/// One call that changes the clocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// The user time, through ptm:sysm and then ptm:sets.
    UserTime(i64),
    /// The hardware clock, set on its next whole second.
    Hardware(i64),
    /// Config blocks 0x30001 and 0x30002 to 0, then saved.
    ClearOffset,
}

impl Change {
    /// The same change made `milliseconds` later.
    pub fn after(self, milliseconds: i64) -> Change {
        match self {
            Change::UserTime(at) => Change::UserTime(at + milliseconds),
            Change::Hardware(at) => Change::Hardware(at + milliseconds),
            Change::ClearOffset => Change::ClearOffset,
        }
    }
}

/// An action's clocks before and after, and the calls between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub action: Action,
    pub before: Reading,
    pub after: Reading,
    pub changes: Vec<Change>,
}

/// What `action` does to `now`, given local network time.
pub fn plan(action: Action, now: Reading, network: Option<i64>) -> Option<Plan> {
    let clocks = |system: i64, hardware: i64| Reading { system, hardware, offset: system - hardware };
    let (after, changes) = match (action, network) {
        (Action::SystemKeepHardware, Some(net)) => (clocks(net, now.hardware), vec![Change::UserTime(net)]),
        (Action::SystemKeepOffset, Some(net)) => {
            (clocks(net, net - now.offset), vec![Change::Hardware(net - now.offset)])
        }
        (Action::HardwareKeepSystem, Some(net)) => {
            (clocks(now.system, net), vec![Change::Hardware(net), Change::UserTime(now.system)])
        }
        (Action::HardwareKeepOffset, Some(net)) => (clocks(net + now.offset, net), vec![Change::Hardware(net)]),
        (Action::SyncToSystem, _) => {
            (clocks(now.system, now.system), vec![Change::ClearOffset, Change::Hardware(now.system)])
        }
        (Action::SyncToHardware, _) => (clocks(now.hardware, now.hardware), vec![Change::UserTime(now.hardware)]),
        (Action::Offset(offset), _) => {
            (clocks(now.hardware + offset, now.hardware), vec![Change::UserTime(now.hardware + offset)])
        }
        (_, None) => return None,
    };
    Some(Plan { action, before: now, after, changes })
}

impl Plan {
    /// The same plan carried out `milliseconds` later.
    pub fn after(&self, milliseconds: i64) -> Plan {
        let changes = self.changes.iter().map(|change| change.after(milliseconds)).collect();
        Plan {
            action: self.action,
            before: self.before.after(milliseconds),
            after: self.after.after(milliseconds),
            changes,
        }
    }

    /// The log line once done, with the new times.
    pub fn note(&self, time_format: TimeFormat, language: Language) -> Note {
        let after = self.after;
        let time = |milliseconds| time_of_day(milliseconds, time_format, language);
        let (system, hardware) = (time(after.system), time(after.hardware));
        let offset = offset_text(after.offset);
        match self.action {
            Action::SystemKeepHardware => Note::clock_system_set(&system, &offset),
            Action::SystemKeepOffset => Note::clock_system_moved(&system, &hardware),
            Action::HardwareKeepSystem => Note::clock_hardware_set(&hardware, &offset),
            Action::HardwareKeepOffset => Note::clock_hardware_moved(&hardware, &system),
            Action::SyncToSystem => Note::clock_synced_system(&system),
            Action::SyncToHardware => Note::clock_synced_hardware(&hardware),
            Action::Offset(_) => Note::clock_offset_set(&offset, &system),
        }
    }
}

/// A hardware clock setting, made on a whole second.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Aligned {
    pub wait_ms: u64,
    /// The time to write once the wait is over.
    pub at: i64,
}

/// The wait until `target`'s next whole second.
pub fn whole_second(target: i64) -> Aligned {
    let wait = (SECOND_MS - target.rem_euclid(SECOND_MS)) % SECOND_MS;
    Aligned { wait_ms: wait as u64, at: target + wait }
}

/// Seconds since 1970 for the date and time formatters.
pub fn unix_seconds(milliseconds: i64) -> u64 {
    (milliseconds.div_euclid(SECOND_MS) + Y2K_UNIX_SECONDS as i64).max(0) as u64
}

/// The console's milliseconds since 1900 as milliseconds since 2000.
pub fn from_1900(milliseconds: u64) -> i64 {
    milliseconds as i64 - ntp::Y2K_SECONDS * SECOND_MS
}

/// Date and time, such as `26 Nov 2026, 14:05:12`.
pub fn moment(milliseconds: i64, date: DateFormat, time_format: TimeFormat, language: Language) -> String {
    time::format_moment(unix_seconds(milliseconds), date, time_format.with_seconds(), language)
}

/// The time of day alone, such as `14:05:12`.
pub fn time_of_day(milliseconds: i64, time_format: TimeFormat, language: Language) -> String {
    time::format_time(unix_seconds(milliseconds), time_format.with_seconds(), language)
}

/// Whole seconds, rounded half away from zero.
fn rounded_seconds(milliseconds: i64) -> i64 {
    let half = if milliseconds < 0 { -SECOND_MS / 2 } else { SECOND_MS / 2 };
    (milliseconds + half) / SECOND_MS
}

/// `h:mm:ss`, hours unbounded.
pub fn hours_minutes_seconds(seconds: u64) -> String {
    format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

/// An offset with its sign, such as `+2:00:03`.
pub fn offset_text(milliseconds: i64) -> String {
    let seconds = rounded_seconds(milliseconds);
    let sign = if seconds < 0 { MINUS } else { '+' };
    format!("{sign}{}", hours_minutes_seconds(seconds.unsigned_abs()))
}

/// Whether an offset reads as zero.
pub fn is_zero(milliseconds: i64) -> bool {
    rounded_seconds(milliseconds) == 0
}

/// How far the system time is from network time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drift {
    pub seconds: u64,
    pub is_behind: bool,
}

/// From network time less system time.
pub fn drift(network_minus_system: i64) -> Drift {
    let seconds = rounded_seconds(network_minus_system);
    Drift { seconds: seconds.unsigned_abs(), is_behind: seconds > 0 }
}

/// A zone such as `UTC+01:00`.
pub fn zone_text(minutes: i16) -> String {
    let sign = if minutes < 0 { MINUS } else { '+' };
    let all = minutes.unsigned_abs();
    format!("UTC{sign}{:02}:{:02}", all / 60, all % 60)
}

/// A zone's words at `utc`: place and offset, or offset.
pub fn zone_name(zone: Zone, utc: u64, language: Language) -> String {
    let offset = zone_text(zone.offset_at(utc));
    zone.name()
        .map_or_else(|| offset.clone(), |place| language.fill(Label::ClocksPlace, &[language.text(place), &offset]))
}

/// The system time's offset from UTC, to 15 minutes.
pub fn guess_zone(system: i64, utc: i64) -> Zone {
    let step = i64::from(ZONE_STEP_MINUTES) * MINUTE_MS;
    let gap = system - utc;
    let steps = (gap + gap.signum() * step / 2) / step;
    Zone::Offset(clamp_zone(steps * i64::from(ZONE_STEP_MINUTES)))
}

fn clamp_zone(minutes: i64) -> i16 {
    minutes.clamp(i64::from(ZONE_WEST_MINUTES), i64::from(ZONE_EAST_MINUTES)) as i16
}

/// Local time in `zone` from UTC, at that moment's offset.
pub fn local(utc: i64, zone: Zone) -> i64 {
    utc + i64::from(zone.offset_at(unix_seconds(utc))) * MINUTE_MS
}

/// The offset editor's four fields.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OffsetFields {
    pub is_negative: bool,
    pub hours: u32,
    pub minutes: u32,
    pub seconds: u32,
}

/// One of the editor's fields, left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Sign,
    Hours,
    Minutes,
    Seconds,
}

impl Field {
    pub const ALL: [Field; 4] = [Field::Sign, Field::Hours, Field::Minutes, Field::Seconds];

    /// The field at `index`; the last one beyond the end.
    pub fn at(index: usize) -> Field {
        Field::ALL[index.min(Field::ALL.len() - 1)]
    }
}

impl OffsetFields {
    /// An offset to the second, within the hours field.
    pub fn of(milliseconds: i64) -> OffsetFields {
        let all = rounded_seconds(milliseconds).unsigned_abs().min(u64::from(OFFSET_HOURS_MAX) * 3600 + 3599);
        OffsetFields {
            is_negative: milliseconds < 0 && all > 0,
            hours: (all / 3600) as u32,
            minutes: (all / 60 % 60) as u32,
            seconds: (all % 60) as u32,
        }
    }

    pub fn to_ms(self) -> i64 {
        let all =
            i64::from(self.hours) * HOUR_MS + i64::from(self.minutes) * MINUTE_MS + i64::from(self.seconds) * SECOND_MS;
        if self.is_negative { -all } else { all }
    }

    /// Steps one field; minutes and seconds wrap, hours stop.
    pub fn step(self, field: Field, by: i32) -> OffsetFields {
        let wrap = |value: u32| (i64::from(value) + i64::from(by)).rem_euclid(60) as u32;
        match field {
            Field::Sign if by % 2 != 0 => OffsetFields { is_negative: !self.is_negative, ..self },
            Field::Sign => self,
            Field::Hours => OffsetFields {
                hours: (i64::from(self.hours) + i64::from(by)).clamp(0, i64::from(OFFSET_HOURS_MAX)) as u32,
                ..self
            },
            Field::Minutes => OffsetFields { minutes: wrap(self.minutes), ..self },
            Field::Seconds => OffsetFields { seconds: wrap(self.seconds), ..self },
        }
    }

    /// The sign, or at least two digits.
    pub fn text(self, field: Field) -> String {
        match field {
            Field::Sign if self.is_negative => MINUS.to_string(),
            Field::Sign => "+".into(),
            Field::Hours => format!("{:02}", self.hours),
            Field::Minutes => format!("{:02}", self.minutes),
            Field::Seconds => format!("{:02}", self.seconds),
        }
    }
}
