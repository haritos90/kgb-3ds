//! Each date format on every month, for the fit tests.

use server::time::{DateFormat, TimeFormat, format_date, format_time, parse_day};

use crate::lang::Language;

/// 00:59:59, 12:59:59 and 23:59:59: the widest of each half day.
const LATE: [u64; 3] = [3599, 12 * 3600 + 3599, 23 * 3600 + 3599];

/// Each month's 28th in each format and language.
pub fn all() -> Vec<String> {
    let days = (1..=12).map(|number| parse_day(&format!("2026-{number:02}-28")).unwrap_or_default());
    let dates = |day| {
        Language::ALL
            .into_iter()
            .flat_map(move |language| DateFormat::ALL.map(|date_format| format_date(day, date_format, language)))
    };
    days.flat_map(dates).collect()
}

/// Late times of each half day, every format and language.
pub fn times() -> Vec<String> {
    let times = |seconds| {
        Language::ALL
            .into_iter()
            .flat_map(move |language| TimeFormat::ALL.map(|time_format| format_time(seconds, time_format, language)))
    };
    LATE.into_iter().flat_map(times).collect()
}
