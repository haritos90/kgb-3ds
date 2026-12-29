//! Wall-clock time as text.

use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lang::{Label, Language, Marks};

mod zone;

pub use zone::{
    OFFSETS, PLACES, Place, Rule, ZONE_EAST_MINUTES, ZONE_STEP_MINUTES, ZONE_WEST_MINUTES, Zone, is_offset,
};

pub const Y2K_UNIX_SECONDS: u64 = 946_684_800;
const MINUTE_SECONDS: u64 = 60;
const HOUR_SECONDS: u64 = 60 * MINUTE_SECONDS;
pub const DAY_SECONDS: u64 = 24 * HOUR_SECONDS;
/// Hours on a 12-hour clock face.
const HALF_DAY_HOURS: u64 = 12;
/// Days from 0000-03-01 to 1970-01-01.
const EPOCH_DAYS: i64 = 719_468;
/// Days in 400 years, after which the calendar repeats.
const ERA_DAYS: i64 = 146_097;
/// Any year: its dates are as wide as another's.
const SAMPLE_YEAR: i64 = 2026;
/// Decimals a duration in seconds shows.
const SECONDS_PLACES: usize = 1;
/// 9999-12-31 23:59:59, the last moment HTTP dates write.
const LAST_HTTP_SECOND: u64 = 253_402_300_799;
/// The years a ZIP file's date can hold.
const DOS_FIRST_YEAR: i64 = 1980;
const DOS_LAST_YEAR: i64 = 2107;
/// Month names as HTTP headers write them, whatever the language.
const HTTP_MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
/// Month names as people read them.
const MONTHS: [Label; 12] = [
    Label::MonthJan,
    Label::MonthFeb,
    Label::MonthMar,
    Label::MonthApr,
    Label::MonthMay,
    Label::MonthJun,
    Label::MonthJul,
    Label::MonthAug,
    Label::MonthSep,
    Label::MonthOct,
    Label::MonthNov,
    Label::MonthDec,
];
/// From 1970-01-01, a Thursday.
const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
/// Seconds since the epoch.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

/// How dates are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DateFormat {
    /// `MM/DD/YYYY`
    #[default]
    MonthDayYear,
    /// `MMM DD, YYYY`
    MonthNameDayYear,
    /// `DD/MM/YYYY`
    DayMonthYear,
    /// `DD MMM YYYY`
    DayMonthNameYear,
    /// `DD.MM.YYYY`
    DayMonthYearDotted,
    /// `YYYY-MM-DD`
    YearMonthDay,
}

impl DateFormat {
    /// In the order of the setting's options.
    pub const ALL: [DateFormat; 6] = [
        DateFormat::MonthDayYear,
        DateFormat::MonthNameDayYear,
        DateFormat::DayMonthYear,
        DateFormat::DayMonthNameYear,
        DateFormat::DayMonthYearDotted,
        DateFormat::YearMonthDay,
    ];

    /// The pattern the settings file and page write.
    pub fn pattern(self) -> &'static str {
        match self {
            DateFormat::MonthDayYear => "MM/DD/YYYY",
            DateFormat::MonthNameDayYear => "MMM DD, YYYY",
            DateFormat::DayMonthYear => "DD/MM/YYYY",
            DateFormat::DayMonthNameYear => "DD MMM YYYY",
            DateFormat::DayMonthYearDotted => "DD.MM.YYYY",
            DateFormat::YearMonthDay => "YYYY-MM-DD",
        }
    }

    pub fn from_pattern(pattern: &str) -> Option<DateFormat> {
        DateFormat::ALL.into_iter().find(|format| format.pattern() == pattern)
    }
}

/// How times of day are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimeFormat {
    /// `HH:MM`
    #[default]
    TwentyFourHour,
    /// `HH:MM:SS`
    TwentyFourHourSeconds,
    /// `h:MM AM`
    TwelveHour,
    /// `h:MM:SS AM`
    TwelveHourSeconds,
}

impl TimeFormat {
    /// In the order of the setting's options.
    pub const ALL: [TimeFormat; 4] = [
        TimeFormat::TwentyFourHour,
        TimeFormat::TwentyFourHourSeconds,
        TimeFormat::TwelveHour,
        TimeFormat::TwelveHourSeconds,
    ];

    /// The pattern the settings file and page write.
    pub fn pattern(self) -> &'static str {
        match self {
            TimeFormat::TwentyFourHour => "HH:MM",
            TimeFormat::TwentyFourHourSeconds => "HH:MM:SS",
            TimeFormat::TwelveHour => "h:MM AM",
            TimeFormat::TwelveHourSeconds => "h:MM:SS AM",
        }
    }

    pub fn from_pattern(pattern: &str) -> Option<TimeFormat> {
        TimeFormat::ALL.into_iter().find(|format| format.pattern() == pattern)
    }

    /// The same clock, 12 or 24 hours, with seconds.
    pub fn with_seconds(self) -> TimeFormat {
        match self {
            TimeFormat::TwentyFourHour | TimeFormat::TwentyFourHourSeconds => TimeFormat::TwentyFourHourSeconds,
            TimeFormat::TwelveHour | TimeFormat::TwelveHourSeconds => TimeFormat::TwelveHourSeconds,
        }
    }
}

/// A date format and a time format.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Formats {
    pub date: DateFormat,
    pub time: TimeFormat,
}

/// A civil date: year, month and day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Civil {
    year: i64,
    month: i64,
    day: i64,
}

impl Civil {
    /// The date `seconds` falls on, after Howard Hinnant.
    fn of(seconds: u64) -> Civil {
        let days = (seconds / DAY_SECONDS) as i64 + EPOCH_DAYS;
        let (era, doe) = (days.div_euclid(ERA_DAYS), days.rem_euclid(ERA_DAYS));
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / (ERA_DAYS - 1)) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        Civil { year: yoe + era * 400 + i64::from(month <= 2), month, day }
    }

    /// Days since 1970, the other way round.
    fn days(self) -> i64 {
        let year = self.year - i64::from(self.month <= 2);
        let (era, yoe) = (year.div_euclid(400), year.rem_euclid(400));
        let doy = (153 * (self.month + if self.month > 2 { -3 } else { 9 }) + 2) / 5 + self.day - 1;
        era * ERA_DAYS + yoe * 365 + yoe / 4 - yoe / 100 + doy - EPOCH_DAYS
    }

    /// Its month's place from 0, for the name lists.
    fn month_at(self) -> usize {
        self.month as usize - 1
    }
}

/// The time of day `seconds` falls on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DayTime {
    hours: u64,
    minutes: u64,
    seconds: u64,
}

impl DayTime {
    fn of(seconds: u64) -> DayTime {
        let since_midnight = seconds % DAY_SECONDS;
        DayTime {
            hours: since_midnight / HOUR_SECONDS,
            minutes: since_midnight % HOUR_SECONDS / MINUTE_SECONDS,
            seconds: since_midnight % MINUTE_SECONDS,
        }
    }
}

/// The year `seconds` falls in.
pub fn year(seconds: u64) -> i64 {
    Civil::of(seconds).year
}

/// Each month's 28th of a year, to measure dates.
pub fn each_month() -> impl Iterator<Item = u64> {
    (1..=12).map(|month| Civil { year: SAMPLE_YEAR, month, day: 28 }.days() as u64 * DAY_SECONDS)
}

/// Midnight starting a `YYYY-MM-DD` day, in seconds since 1970.
pub fn parse_day(text: &str) -> Option<u64> {
    let mut parts = text.trim().splitn(3, '-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
    let civil = Civil { year, month, day };
    let is_real = (1..=12).contains(&month) && (1..=31).contains(&day) && Civil::of(0).year <= year;
    is_real.then(|| civil.days() as u64 * DAY_SECONDS)
}

pub fn format_date(seconds: u64, format: DateFormat, language: Language) -> String {
    let civil = Civil::of(seconds);
    let (year, month, day) = (civil.year, civil.month, civil.day);
    let name = || language.text(MONTHS[civil.month_at()]);
    match format {
        DateFormat::MonthDayYear => format!("{month:02}/{day:02}/{year}"),
        DateFormat::MonthNameDayYear => format!("{} {day:02}, {year}", name()),
        DateFormat::DayMonthYear => format!("{day:02}/{month:02}/{year}"),
        DateFormat::DayMonthNameYear => format!("{day:02} {} {year}", name()),
        DateFormat::DayMonthYearDotted => format!("{day:02}.{month:02}.{year}"),
        DateFormat::YearMonthDay => format!("{year}-{month:02}-{day:02}"),
    }
}

pub fn format_time(total_seconds: u64, format: TimeFormat, language: Language) -> String {
    let DayTime { hours, minutes, seconds } = DayTime::of(total_seconds);
    let face = (hours + HALF_DAY_HOURS - 1) % HALF_DAY_HOURS + 1;
    let half = |time: &str| language.fill(if hours < HALF_DAY_HOURS { Label::TimeAm } else { Label::TimePm }, &[time]);
    match format {
        TimeFormat::TwentyFourHour => format!("{hours:02}:{minutes:02}"),
        TimeFormat::TwentyFourHourSeconds => clock_seconds(total_seconds),
        TimeFormat::TwelveHour => half(&format!("{face}:{minutes:02}")),
        TimeFormat::TwelveHourSeconds => half(&format!("{face}:{minutes:02}:{seconds:02}")),
    }
}

/// `HH:MM:SS` on the 24-hour clock, alike in every language.
pub fn clock_seconds(total_seconds: u64) -> String {
    let DayTime { hours, minutes, seconds } = DayTime::of(total_seconds);
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

/// Date and time in their formats, joined by the language.
pub fn format_moment(seconds: u64, date: DateFormat, time: TimeFormat, language: Language) -> String {
    joined(Label::TimeMoment, seconds, (date, time), language)
}

/// Like `format_moment`, joined as a row of a list is.
pub fn format_moment_tight(seconds: u64, date: DateFormat, time: TimeFormat, language: Language) -> String {
    joined(Label::TimeMomentTight, seconds, (date, time), language)
}

/// Whether two timestamps fall on the same calendar day.
pub fn is_same_day(first: u64, second: u64) -> bool {
    first / DAY_SECONDS == second / DAY_SECONDS
}

/// Time on `now`'s day, else tight date and time.
pub fn format_recent(seconds: u64, now: u64, formats: Formats, language: Language) -> String {
    if is_same_day(seconds, now) {
        format_time(seconds, formats.time, language)
    } else {
        format_moment_tight(seconds, formats.date, formats.time, language)
    }
}

fn joined(label: Label, seconds: u64, (date, time): (DateFormat, TimeFormat), language: Language) -> String {
    language.fill(label, &[&format_date(seconds, date, language), &format_time(seconds, time, language)])
}

/// A date and time as ZIP files pack them.
pub fn dos_stamp(total_seconds: u64) -> u32 {
    let (civil, DayTime { hours, minutes, seconds }) = (Civil::of(total_seconds), DayTime::of(total_seconds));
    let years = (civil.year - DOS_FIRST_YEAR).clamp(0, DOS_LAST_YEAR - DOS_FIRST_YEAR) as u32;
    let date = years << 9 | (civil.month as u32) << 5 | civil.day as u32;
    date << 16 | (hours as u32) << 11 | (minutes as u32) << 5 | (seconds / 2) as u32
}

/// `YYYYMMDD-HHMMSS`, to name a saved file.
pub fn file_stamp(total_seconds: u64) -> String {
    let (civil, DayTime { hours, minutes, seconds }) = (Civil::of(total_seconds), DayTime::of(total_seconds));
    format!("{}{:02}{:02}-{hours:02}{minutes:02}{seconds:02}", civil.year, civil.month, civil.day)
}

/// The moment a `file_stamp` names; none for other text.
pub fn parse_file_stamp(text: &str) -> Option<u64> {
    let (day, clock) = text.split_once('-')?;
    let is_digits = |part: &str, length: usize| part.len() == length && part.bytes().all(|byte| byte.is_ascii_digit());
    if !is_digits(day, 8) || !is_digits(clock, 6) {
        return None;
    }
    let number = |part: &str, at: usize, length: usize| part[at..at + length].parse::<u64>().ok();
    let midnight = parse_day(&format!("{}-{}-{}", &day[..4], &day[4..6], &day[6..]))?;
    let (hours, minutes, seconds) = (number(clock, 0, 2)?, number(clock, 2, 2)?, number(clock, 4, 2)?);
    let is_real = hours < 24 && minutes < 60 && seconds < 60;
    is_real.then(|| midnight + hours * HOUR_SECONDS + minutes * MINUTE_SECONDS + seconds)
}

/// Seconds with one decimal, as a log line gives them.
pub fn seconds(took: Duration, marks: Marks) -> String {
    marks.number(took.as_secs_f64(), SECONDS_PLACES)
}

/// Seconds of an HTTP date in `http_date`'s form.
pub fn parse_http_date(text: &str) -> Option<u64> {
    let mut parts = text.split(' ').skip(1);
    let (day, month, year, clock) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let month = HTTP_MONTHS.iter().position(|name| *name == month)? + 1;
    let midnight = parse_day(&format!("{year}-{month:02}-{day}"))?;
    let mut units = clock.split(':');
    let hours: u64 = units.next()?.parse().ok()?;
    let minutes: u64 = units.next()?.parse().ok()?;
    let seconds: u64 = units.next()?.parse().ok()?;
    (hours < 24 && minutes < 60 && seconds < 60).then_some(())?;
    let at = midnight.checked_add(hours * 3600 + minutes * 60 + seconds)?;
    // Any other spelling, weekday included, is refused.
    (http_date(at).to_string() == text).then_some(at)
}

/// A time as HTTP headers write it.
pub fn http_date(seconds: u64) -> impl fmt::Display {
    let seconds = seconds.min(LAST_HTTP_SECOND);
    let civil = Civil::of(seconds);
    let DayTime { hours, minutes, seconds: second } = DayTime::of(seconds);
    let weekday = WEEKDAYS[(seconds / DAY_SECONDS % WEEKDAYS.len() as u64) as usize];
    let (day, name, year) = (civil.day, HTTP_MONTHS[civil.month_at()], civil.year);
    fmt::from_fn(move |formatter| {
        write!(formatter, "{weekday}, {day:02} {name} {year:04} {hours:02}:{minutes:02}:{second:02} GMT")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EN: Language = Language::DEFAULT;

    #[test]
    fn a_moment_joins_date_and_time() {
        assert_eq!(
            format_moment(0, DateFormat::DayMonthNameYear, TimeFormat::TwentyFourHour, EN),
            "01 Jan 1970, 00:00"
        );
    }

    #[test]
    fn a_list_row_joins_them_tighter() {
        let tight = format_moment_tight(0, DateFormat::DayMonthNameYear, TimeFormat::TwelveHour, EN);
        assert_eq!(tight, "01 Jan 1970 12:00 AM");
    }

    #[test]
    fn recent_shows_time_today_and_date_and_time_on_other_days() {
        let midnight = parse_day("2026-11-25").unwrap();
        let now = midnight + 14 * HOUR_SECONDS + 5 * MINUTE_SECONDS;
        let clock_24 = Formats { date: DateFormat::DayMonthNameYear, time: TimeFormat::TwentyFourHour };
        let clock_12 = Formats { date: DateFormat::MonthNameDayYear, time: TimeFormat::TwelveHour };
        assert!(is_same_day(midnight, now) && is_same_day(midnight + DAY_SECONDS - 1, now));
        assert!(!is_same_day(midnight - 1, now) && !is_same_day(midnight + DAY_SECONDS, now));
        assert_eq!(format_recent(now, now, clock_24, EN), "14:05");
        assert_eq!(format_recent(midnight, now, clock_12, EN), "12:00 AM");
        assert_eq!(format_recent(midnight - 1, now, clock_24, EN), "24 Nov 2026 23:59");
        assert_eq!(format_recent(midnight - 1, now, clock_12, EN), "Nov 24, 2026 11:59 PM");
    }

    #[test]
    fn a_file_stamp_sorts_as_it_reads() {
        assert_eq!(file_stamp(1_000_000_000), "20010909-014640");
        assert_eq!(file_stamp(0), "19700101-000000");
        assert_eq!(parse_file_stamp(&file_stamp(1_000_000_000)), Some(1_000_000_000));
        for text in ["20010909-0146", "20010909-016640", "2001090x-014640", ".20010909-014640", "20011309-014640"] {
            assert_eq!(parse_file_stamp(text), None, "{text}");
        }
    }

    #[test]
    fn a_zip_stamp_packs_date_over_time_in_two_second_steps() {
        // 2001-09-09 01:46:40.
        assert_eq!(dos_stamp(1_000_000_000), 0x2B29_0DD4);
        assert_eq!(dos_stamp(0), 0x0021_0000);
        assert_eq!(dos_stamp(u64::MAX / 4) >> 25, 127);
    }

    #[test]
    fn dates_and_times() {
        let date = |format| format_date(1_000_000_000, format, EN);
        let time = |format| format_time(1_000_000_000, format, EN);
        assert_eq!(
            (date(DateFormat::MonthDayYear), time(TimeFormat::TwentyFourHour)),
            ("09/09/2001".into(), "01:46".into())
        );
        assert_eq!(date(DateFormat::MonthNameDayYear), "Sep 09, 2001");
        assert_eq!(time(TimeFormat::TwelveHourSeconds), "1:46:40 AM");
        assert_eq!(time(TimeFormat::TwentyFourHourSeconds), "01:46:40");
        assert_eq!(date(DateFormat::DayMonthNameYear), "09 Sep 2001");
        assert_eq!(date(DateFormat::DayMonthYearDotted), "09.09.2001");
        let leap = 951_782_400 + 13 * HOUR_SECONDS;
        assert_eq!(format_date(leap, DateFormat::YearMonthDay, EN), "2000-02-29");
        assert_eq!(format_time(leap, TimeFormat::TwelveHour, EN), "1:00 PM");
        assert_eq!(format_date(0, DateFormat::DayMonthYear, EN), "01/01/1970");
        assert_eq!(format_time(0, TimeFormat::TwelveHour, EN), "12:00 AM");
    }

    #[test]
    fn formats_read_back_from_their_patterns() {
        assert!(
            DateFormat::ALL
                .into_iter()
                .all(|date_format| DateFormat::from_pattern(date_format.pattern()) == Some(date_format))
        );
        assert!(
            TimeFormat::ALL
                .into_iter()
                .all(|time_format| TimeFormat::from_pattern(time_format.pattern()) == Some(time_format))
        );
        assert_eq!((DateFormat::from_pattern("DD-MM"), TimeFormat::from_pattern("25h")), (None, None));
        let seconds = TimeFormat::ALL.map(TimeFormat::with_seconds);
        assert_eq!(seconds.map(TimeFormat::pattern), ["HH:MM:SS", "HH:MM:SS", "h:MM:SS AM", "h:MM:SS AM"]);
    }

    #[test]
    fn days_read_and_write_both_ways() {
        // 2026-10-13 and 2026-02-02.
        const OCT_13: u64 = 1_791_849_600;
        const FEB_02: u64 = 1_769_990_400;
        assert_eq!(parse_day("2026-10-13"), Some(OCT_13));
        assert_eq!(parse_day("1970-01-01"), Some(0));
        assert_eq!(parse_day("2000-02-29"), Some(951_782_400));
        assert!(
            ["", "2026-13-01", "2026-10", "1969-12-31", "soon", "2026-1x-01"]
                .iter()
                .all(|text| parse_day(text).is_none())
        );
        let whole = |format| format_date(FEB_02 + 3600, format, EN);
        assert_eq!(whole(DateFormat::DayMonthNameYear), "02 Feb 2026");
        assert_eq!(whole(DateFormat::MonthNameDayYear), "Feb 02, 2026");
        assert_eq!(whole(DateFormat::MonthDayYear), "02/02/2026");
        assert_eq!(whole(DateFormat::DayMonthYearDotted), "02.02.2026");
        assert_eq!(whole(DateFormat::YearMonthDay), "2026-02-02");
        assert_eq!(format_date(OCT_13, DateFormat::DayMonthYear, EN), "13/10/2026");
        let all = (0..20_000).map(|day| day * DAY_SECONDS);
        assert!(all.into_iter().all(|seconds| Civil::of(seconds).days() as u64 * DAY_SECONDS == seconds));
    }

    #[test]
    fn seconds_show_one_decimal() {
        let seconds = |milliseconds| seconds(Duration::from_millis(milliseconds), Language::DEFAULT.marks());
        assert_eq!([seconds(380), seconds(10_040)], ["0.4", "10.0"]);
    }

    #[test]
    fn http_dates() {
        assert_eq!(http_date(0).to_string(), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(http_date(Y2K_UNIX_SECONDS).to_string(), "Sat, 01 Jan 2000 00:00:00 GMT");
        assert_eq!(http_date(1_000_000_000).to_string(), "Sun, 09 Sep 2001 01:46:40 GMT");
        assert_eq!(http_date(u64::MAX).to_string(), "Fri, 31 Dec 9999 23:59:59 GMT");
        assert_eq!(parse_http_date("Sun, 09 Sep 2001 01:46:40 GMT"), Some(1_000_000_000));
        let odd = ["Mon, 09 Sep 2001 01:46:40 GMT", "Sun, 9 Sep 2001 01:46:40 GMT", "Sun, 09 Sep 2001 01:46:40 UTC"];
        assert!(odd.iter().all(|text| parse_http_date(text).is_none()), "{odd:?}");
        assert_eq!(parse_http_date("Sunday, 09-Sep-01 01:46:40 GMT"), None);
    }
}
