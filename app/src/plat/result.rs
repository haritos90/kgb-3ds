//! The services' result codes as `io::Error`.

use std::io::{self, ErrorKind};

use ctru_sys::{R_DESCRIPTION, R_MODULE, R_SUMMARY};
use server::failure::Failure;

use crate::platform::Answer;

/// Module and summary names, as libctru lists them.
const NAMES: &str = include_str!("result_codes.tsv");
/// The table's parts.
const MODULE: &str = "module";
const SUMMARY: &str = "summary";

/// File system codes for a missing or unformatted path.
const PATH_MISSING: [u32; 3] = [0xC880_4478, 0xC920_44FA, 0xC8A0_4555];
const PATH_EXISTS: u32 = 0x0820_44BE;
const ARCHIVE_FULL: u32 = 0x0860_44D2;
/// File system code for a path it cannot take.
const PATH_INVALID: u32 = 0xE0E0_46BE;
/// File system code for a name or path too long.
const PATH_TOO_LONG: u32 = 0xE0E0_46BF;

pub fn check(code: ctru_sys::Result) -> io::Result<()> {
    answered(code).map_err(error)
}

/// The bare code, for threads too small for an `io::Error`.
pub fn answered(code: ctru_sys::Result) -> Answer {
    if code >= 0 { Ok(()) } else { Err(code) }
}

pub fn error(code: ctru_sys::Result) -> io::Error {
    let kind = kind(code);
    Failure::of_kind(kind).io_with(kind, detail(code))
}

/// The code in hex, with its module and summary.
pub fn detail(code: ctru_sys::Result) -> String {
    format!("{:08X} ({})", code as u32, describe(code))
}

/// Concise text for a non-OS `ctru::Error`.
fn ctru_text(failure: ctru::Error) -> String {
    match failure {
        ctru::Error::Os(code) => detail(code),
        ctru::Error::Libc(err) | ctru::Error::Other(err) => err,
        ctru::Error::ServiceAlreadyActive => "service already active".into(),
        ctru::Error::OutputAlreadyRedirected => "output already redirected".into(),
        ctru::Error::BufferTooShort { provided, wanted } => format!("buffer too short ({provided} < {wanted})"),
        _ => "ctru error".into(),
    }
}

/// A ctru-rs failure, as the raw calls report theirs.
pub fn from_ctru(failure: ctru::Error) -> io::Error {
    match failure {
        ctru::Error::Os(code) => error(code),
        other => Failure::Failed.io_with(ErrorKind::Other, ctru_text(other)),
    }
}

fn kind(raw_result: ctru_sys::Result) -> ErrorKind {
    match raw_result as u32 {
        code if PATH_MISSING.contains(&code) => ErrorKind::NotFound,
        PATH_INVALID => ErrorKind::InvalidInput,
        PATH_TOO_LONG => ErrorKind::InvalidFilename,
        PATH_EXISTS => ErrorKind::AlreadyExists,
        ARCHIVE_FULL => ErrorKind::StorageFull,
        // File system descriptions, grouped as 3dbrew lists them.
        _ => match R_DESCRIPTION(raw_result) {
            100..=179 | 250 => ErrorKind::NotFound,
            180..=199 => ErrorKind::AlreadyExists,
            200..=219 => ErrorKind::StorageFull,
            630..=660 => ErrorKind::PermissionDenied,
            _ => ErrorKind::Other,
        },
    }
}

/// The name `part` gives `number`, else the number.
fn name(part: &str, number: u8) -> String {
    let row = |line: &'static str| {
        let mut cells = line.split('\t');
        Some((cells.next()?, cells.next()?.parse::<u8>().ok()?, cells.next()?))
    };
    let found = NAMES.lines().filter_map(row).find(|(at, n, _)| *at == part && *n == number);
    found.map_or_else(|| number.to_string(), |(_, _, name)| name.to_string())
}

/// Module and summary of a result code.
fn describe(code: ctru_sys::Result) -> String {
    format!("{}, {}", name(MODULE, R_MODULE(code)), name(SUMMARY, R_SUMMARY(code)))
}
