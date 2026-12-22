//! How a store's version stands to an installed one.

use std::cmp::Ordering;

use super::Installed;
use crate::version::Version;

/// What a store's version is beside the noted one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offered {
    Same,
    Newer,
    /// No update: the store went back.
    Older,
}

impl Installed {
    /// What `version`, out on the day `released`, is beside it.
    pub fn offered(&self, version: &str, released: &str) -> Offered {
        let has_days = !released.is_empty() && !self.released.is_empty();
        let days = if has_days { released.cmp(self.released.as_str()) } else { Ordering::Equal };
        let is_same = version == self.version;
        let numbers = || Version::parse(version).zip(Version::parse(&self.version));
        match days {
            Ordering::Greater => Offered::Newer,
            _ if is_same => Offered::Same,
            Ordering::Less => Offered::Older,
            // On one day, or on none, the numbers tell.
            Ordering::Equal if numbers().is_some_and(|(offered, here)| offered < here) => Offered::Older,
            Ordering::Equal => Offered::Newer,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_day_tells_what_a_version_is_and_then_its_numbers() {
        let cases = [
            ("1.2.0", "2026-05-02", Offered::Newer),
            // Authors change how they count.
            ("0.9", "2026-05-02", Offered::Newer),
            ("1.1.0", "2026-05-02", Offered::Newer),
            ("1.1.0", "2026-05-01", Offered::Same),
            ("1.1.0", "2026-04-30", Offered::Same),
            ("1.1.0", "", Offered::Same),
            ("1.2.0", "2026-04-30", Offered::Older),
            ("1.0.0", "2026-05-01", Offered::Older),
            ("1.0.0", "", Offered::Older),
            ("1.2.0", "2026-05-01", Offered::Newer),
            ("nightly", "2026-05-01", Offered::Newer),
        ];
        let run = Installed { version: "1.1.0".into(), released: "2026-05-01".into(), ..Installed::default() };
        for (version, released, offered) in cases {
            assert_eq!(run.offered(version, released), offered, "{version} of {released:?}");
        }
    }
}
