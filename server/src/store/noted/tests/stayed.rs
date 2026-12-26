//! Titles that a release's script leaves as they were.

use super::exact::{Bench, HOUR, STILL, read, recorded};
use super::reading::{Told, number, told};
use super::*;
use crate::platform::Titles as _;
use crate::store::Order as Run;
use crate::store::tests::{Rig, TITLE, order};

const FILE: &str = "/3ds/Sample.3dsx";

impl Bench {
    /// Installs `version`, whose script places a file alone.
    fn place(&self, version: &str, text: &str) {
        self.rig.serve("/b.3dsx", text.as_bytes());
        let step: [(&str, &[&str]); 1] = [("downloadFile", &["file", "https://example.com/b.3dsx", "output", FILE])];
        let run = Run { origin: self.origin.clone(), version: version.into(), ..order("Sample", "a", &step) };
        let Bench { rig, .. } = self;
        Rig::end(rig, &rig.start(run)).unwrap();
    }

    /// Told where v1.3 is the newest release.
    fn told_newest(&self) -> Told {
        let titles = self.rig.system.titles(false).unwrap();
        self.card.told(&self.origin, &app("Sample", "v1.3", "2026-05-01"), &titles)
    }
}

/// What KGB's record says of the newest release.
fn newest() -> Told {
    told(Shown::Installed, "v1.3", Source::Record)
}

#[test]
fn a_title_that_stayed_is_known_whatever_the_clock_says() {
    for origin in origins() {
        // Its time is an hour ahead of every run's.
        let bench = Bench::new("stayed-clock", &origin, true);
        bench.place("v1.3", "new");
        assert_eq!(bench.told_newest(), newest());
        assert_eq!(bench.note().0, format!("=\t{TITLE:016X}\t{STILL}/{}/stayed", bench.at));
        for at in [bench.at + 60, bench.at - 60, bench.at - 2 * HOUR] {
            bench.replace(STILL, at);
            assert_eq!(bench.told_newest(), read("1.0.0"), "{at}");
        }
    }
}

#[test]
fn what_replaced_a_title_before_the_run_is_older_than_its_file() {
    for origin in origins() {
        for (is_dated, version) in [(true, STILL), (true, number(1, 1)), (false, number(1, 1))] {
            let bench = Bench::new("stayed-replaced", &origin, is_dated);
            let at = bench.at + 60;
            if is_dated {
                bench.replace(version, at);
            } else {
                bench.renumber(version);
            }
            bench.place("v1.3", "new");
            assert_eq!(bench.told_newest(), newest(), "{is_dated} {version}");
            // The same release once more brings no new copy.
            bench.place("v1.3", "again");
            assert_eq!(bench.told_newest(), newest(), "{is_dated} {version}: twice");
            bench.renumber(number(1, 2));
            assert_eq!(bench.told_newest(), read("1.2.0"), "{is_dated} {version}: replaced since");
        }
    }
}

#[test]
fn a_release_that_leaves_its_own_title_out_keeps_it_exact() {
    for origin in origins() {
        let bench = Bench::new("stayed-own", &origin, true);
        let line = bench.note().0;
        bench.place("v1.2", "new");
        assert_eq!((bench.note().0, bench.told()), (line, recorded()));
        // Another copy, then the same release once more.
        bench.replace(STILL, bench.at + 60);
        assert_eq!(bench.told(), read("1.0.0"));
        bench.place("v1.2", "again");
        assert_eq!(bench.told(), recorded());
    }
}
