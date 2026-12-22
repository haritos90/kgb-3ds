//! The trusted time: certificates that ended before it fail.

/// The build's commit time; a console build fails without it.
#[cfg(target_os = "horizon")]
const COMMITTED: Option<u64> = Some(seconds(env!("SOURCE_DATE_EPOCH")));
#[cfg(not(target_os = "horizon"))]
const COMMITTED: Option<u64> = match option_env!("SOURCE_DATE_EPOCH") {
    Some(text) => Some(seconds(text)),
    None => None,
};

/// Seconds from decimal digits; anything else stops the build.
#[expect(clippy::panic, reason = "const-evaluated at compile time to reject invalid SOURCE_DATE_EPOCH")]
const fn seconds(text: &str) -> u64 {
    match u64::from_str_radix(text, 10) {
        Ok(seconds) => seconds,
        Err(_) => panic!("SOURCE_DATE_EPOCH"),
    }
}

/// The app's date: its build's, never before its list's.
pub fn built() -> u64 {
    COMMITTED.unwrap_or(0).max(super::listed())
}

#[cfg(test)]
mod tests;
