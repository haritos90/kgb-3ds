//! How a store's version stands to an installed one.

use std::cmp::Ordering;

use super::{Installed, Noted, Origin};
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
    #[optimize(size)]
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

impl Noted {
    /// The runs that tell of an app, oldest version first.
    #[optimize(size)]
    pub fn speakers(&self, origin: &Origin, app: &str) -> Vec<&Installed> {
        let mut left: Vec<&Installed> = self.installed.iter().filter(|run| run.is_of(origin, app)).collect();
        // An extra says nothing of the program it goes with.
        if left.iter().any(|run| run.placed.has_program()) {
            left.retain(|run| run.placed.has_program());
        }
        let is_older = |run: &Installed, than: &Installed| run.offered(&than.version, &than.released) == Offered::Newer;
        let mut speakers = Vec::with_capacity(left.len());
        while !left.is_empty() {
            let oldest = (1..left.len()).fold(0, |at, next| if is_older(left[next], left[at]) { next } else { at });
            speakers.push(left.remove(oldest));
        }
        speakers
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[optimize(size)]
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
