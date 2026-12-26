//! A title's record, held to how it was installed.

use super::reading::{Told, judged, number, told};
use super::*;
use crate::platform::Titles as _;
use crate::store::Order as Run;
use crate::store::follow::{Ask, Follow};
use crate::store::tests::{Rig, TITLE, answer, order, package, rig};
use crate::time::{DAY_SECONDS, now};

pub(super) const TMD: &str = "Nintendo 3DS/0123456789abcdef0123456789abcdef/00000000000000000000000000000000/title/00040000/00099900/\
                   content/00000000.tmd";
pub(super) const HOUR: u64 = 60 * 60;
/// Every package of the app says 1.0.0.
pub(super) const STILL: u16 = number(1, 0);

/// The newest release of an app, as KGB installed it.
pub(super) struct Bench {
    pub(super) rig: Rig,
    pub(super) card: Card,
    pub(super) origin: Origin,
    /// The title's own time.
    pub(super) at: u64,
}

impl Bench {
    /// `is_dated` unless the title's time cannot be read.
    pub(super) fn new(test: &str, origin: &Origin, is_dated: bool) -> Bench {
        let rig = rig(&format!("exact-{test}"));
        let fs = Storages::new(Arc::new(HostFs::new(&rig.root).unwrap()));
        let card = Card { twl: rig.root.clone(), root: rig.root.clone(), fs, files: Vec::new(), firms: Vec::new() };
        // However long it takes, the run began before.
        let bench = Bench { rig, card, origin: origin.clone(), at: now() + HOUR };
        bench.rig.serve("/a.cia", &package(STILL));
        if is_dated {
            bench.date(bench.at);
        }
        bench.install();
        bench
    }

    fn start(&self) -> Arc<Follow> {
        let steps: [(&str, &[&str]); 3] = [
            ("downloadFile", &["file", "https://example.com/a.cia", "output", "/a.cia"]),
            ("installCia", &["file", "/a.cia"]),
            ("deleteFile", &["file", "/a.cia"]),
        ];
        let run = Run { origin: self.origin.clone(), version: "v1.2".into(), ..order("Sample", "a", &steps) };
        self.rig.start(run)
    }

    /// Installs it without a question.
    pub(super) fn install(&self) {
        self.rig.end(&self.start()).unwrap();
    }

    /// The note's line of the title, and its whole text.
    pub(super) fn note(&self) -> (String, String) {
        let text = std::fs::read_to_string(self.rig.root.join(&STORE_FILE[1..])).unwrap();
        (text.lines().find(|line| line.starts_with('=')).unwrap().into(), text)
    }

    /// Leaves the note only the title's ID.
    pub(super) fn blank(&self) {
        let ((line, text), blank) = (self.note(), format!("=\t{TITLE:016X}"));
        std::fs::write(self.rig.root.join(&STORE_FILE[1..]), text.replace(&line, &blank)).unwrap();
    }

    /// Gives the title's folder the time `seconds`.
    pub(super) fn date(&self, seconds: u64) {
        self.rig.put(TMD, "");
        let file = std::fs::File::options().write(true).open(self.rig.root.join(TMD)).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds)).unwrap();
    }

    /// Another tool installs the title anew.
    pub(super) fn replace(&self, version: u16, at: u64) {
        self.renumber(version);
        self.date(at);
    }

    /// The same, where nothing tells its time.
    pub(super) fn renumber(&self, version: u16) {
        self.rig.system.delete_title(TITLE, Media::Sd).unwrap();
        self.rig.system.add_title(Title { id: TITLE, version, ..paddle(version) });
    }

    /// Told with the title listed as installed at `kept`.
    fn told_with(&self, kept: Option<u64>) -> Told {
        self.told_beside(app("Sample", "v1.2", "2026-05-01"), kept)
    }

    /// The same where the newest release is `newest`.
    fn told_beside(&self, newest: Release, kept: Option<u64>) -> Told {
        let titles = self.rig.system.titles(false).unwrap();
        let titles: Vec<Title> = titles.iter().map(|title| Title { installed: kept, ..title.clone() }).collect();
        self.card.told(&self.origin, &Release { ids: vec![0x999], ..newest }, &titles)
    }

    pub(super) fn told(&self) -> Told {
        self.told_with(None)
    }
}

/// What KGB's record says of the app.
pub(super) fn recorded() -> Told {
    told(Shown::Installed, "v1.2", Source::Record)
}

/// What the title alone says of the app.
pub(super) fn read(version: &str) -> Told {
    told(Shown::Update, version, Source::Title)
}

#[test]
fn a_record_holds_while_number_and_time_are_as_left() {
    for origin in origins() {
        let bench = Bench::new("left", &origin, true);
        assert_eq!(bench.told(), recorded());
        let at = bench.at;
        for (version, at, says) in [(STILL, at + 60, "1.0.0"), (STILL, at - 60, "1.0.0"), (number(1, 1), at, "1.1.0")] {
            bench.replace(version, at);
            assert_eq!(bench.told(), read(says), "{version} at {at}");
        }
        // A list read earlier still has the time KGB left.
        bench.replace(STILL, at - 60);
        assert_eq!(bench.told_with(Some(at)), read("1.0.0"));
        bench.replace(STILL, at);
        assert_eq!(bench.told(), recorded(), "nothing tells them apart");
        std::fs::remove_file(bench.rig.root.join(TMD)).unwrap();
        assert_eq!((bench.told(), bench.told_with(Some(at))), (read("1.0.0"), recorded()));
    }
}

#[test]
fn an_earlier_note_holds_for_a_day_until_the_next_install() {
    for origin in origins() {
        let bench = Bench::new("earlier", &origin, true);
        let (at, earlier) = (bench.at, format!("=\t{TITLE:016X}"));
        assert_eq!(bench.note().0, format!("{earlier}\t{STILL}/{at}"));
        bench.blank();
        assert_eq!(bench.note().0, earlier);
        for (version, later, says) in [
            (STILL, 0, recorded()),
            (number(1, 1), 60, recorded()),
            (STILL, 2 * DAY_SECONDS, read("1.0.0")),
            (STILL, 60, recorded()),
        ] {
            bench.replace(version, at + later);
            assert_eq!(bench.told(), says, "{version} {later} later");
        }
        bench.install();
        assert_eq!(bench.note().0, format!("{earlier}\t{STILL}/{}", at + 60));
        bench.replace(STILL, at);
        assert_eq!(bench.told(), read("1.0.0"));
    }
}

#[test]
fn a_title_whose_time_was_not_read_goes_by_its_number_and_day() {
    for origin in origins() {
        let (bench, line) = (Bench::new("undated", &origin, false), format!("=\t{TITLE:016X}\t{STILL}/"));
        assert_eq!((bench.told(), bench.note().0), (recorded(), line));
        for (version, later, says) in
            [(STILL, 60, recorded()), (STILL, 2 * DAY_SECONDS, read("1.0.0")), (number(1, 1), 60, read("1.1.0"))]
        {
            bench.replace(version, bench.at + later);
            assert_eq!(bench.told(), says, "{version} {later} later");
        }
    }
}

#[test]
fn a_newest_releases_lower_number_asks_for_no_update_forever() {
    for origin in origins() {
        // The list read each number from another package.
        let of = |bench: &Bench, minor: u16, released: &str| {
            let packed = Some(number(1, minor));
            bench.told_beside(Release { packed, ..app("Sample", &format!("v1.{minor}"), released) }, None)
        };
        let newest = |bench: &Bench| of(bench, 2, "2026-05-01");
        let bench = Bench::new("lower", &origin, true);
        assert_eq!(newest(&bench), judged(Shown::Installed, "1.0.0", Source::Title));
        assert_eq!(of(&bench, 3, "2026-06-01"), read("1.0.0"), "a release after it");
        bench.blank();
        assert!(bench.complete());
        assert_eq!(newest(&bench), read("1.0.0"), "another tool's copy of that day may be the one read");
        bench.replace(STILL, bench.at + 60);
        assert_eq!(newest(&bench), read("1.0.0"), "another copy");
        assert_eq!(newest(&Bench::new("lower-undated", &origin, false)), read("1.0.0"), "a time that was not read");
    }
}

#[test]
fn an_older_releases_higher_number_still_offers_its_update() {
    for origin in origins() {
        let bench = Bench::new("higher", &origin, true);
        let of = |bench: &Bench| {
            let packed = Some(number(0, 9));
            bench.told_beside(Release { packed, ..app("Sample", "v1.3", "2026-06-01") }, None)
        };
        assert_eq!(of(&bench), told(Shown::Update, "v1.2", Source::Record));
        // Another tool's copy may be the newest one.
        let newest = told(Shown::Installed, "", Source::Title);
        bench.replace(STILL, bench.at + 60);
        assert_eq!(of(&bench), newest, "another copy");
        bench.replace(STILL, bench.at);
        bench.blank();
        assert!(bench.complete());
        assert_eq!(of(&bench), newest, "not known to be KGB's own");
    }
}

#[test]
fn a_title_put_over_the_apps_own_that_day_is_asked_about() {
    for origin in origins() {
        let bench = Bench::new("asked", &origin, true);
        bench.install();
        bench.replace(STILL, bench.at + 60);
        let follow = bench.start();
        let Ask::Title(asked) = answer(&follow, true) else { panic!("another question") };
        assert_eq!((asked.title, bench.rig.end(&follow)), (TITLE, Ok(())));
        bench.install();
    }
}
