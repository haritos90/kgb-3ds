//! Earlier notes, made exact by what is read once.

use super::exact::{Bench, HOUR, STILL, TMD, read, recorded};
use super::reading::{NEWER, NEWEST, Told, number, run, told};
use super::*;
use crate::platform::Titles as _;
use crate::store::note::Stamp;
use crate::store::tests::TITLE;
use crate::time::DAY_SECONDS;

/// A DSi homebrew title, which only TWL NAND dates.
const DS_TYPE: u64 = 0x0004_8004_4B4A_4F4A;

impl Bench {
    /// Completes the note as the worker that read the card.
    pub(super) fn complete(&self) -> bool {
        let is_partial = NotedApps::read(&self.card.fs, &[]).is_partial();
        if is_partial {
            self.completed();
        }
        is_partial
    }

    /// The note's line of the title, completed.
    fn completed(&self) -> String {
        self.rig.store.notes.complete(&self.card.fs, self.rig.system.as_ref(), &self.rig.state).unwrap();
        self.note().0
    }
}

/// The title's line with these cells after its ID.
fn line(cells: &str) -> String {
    format!("=\t{TITLE:016X}{cells}")
}

#[test]
fn an_earlier_notes_title_is_completed_once_and_exact_from_then_on() {
    for origin in origins() {
        let bench = Bench::new("completed", &origin, true);
        assert!(!bench.complete(), "nothing is missing");
        let (at, whole) = (bench.at, line(&format!("\t{STILL}/{}/late", bench.at)));
        // An earlier version that saves the note drops the cell.
        for when in ["at first", "after an earlier version"] {
            bench.blank();
            assert_eq!(bench.told(), recorded(), "{when}");
            assert!(bench.complete(), "{when}");
            assert_eq!((bench.note().0, bench.told()), (whole.clone(), recorded()), "{when}");
            assert!(!bench.complete(), "{when}: it is read once");
            for (version, on, says) in [(STILL, at + 60, "1.0.0"), (number(1, 1), at, "1.1.0")] {
                bench.replace(version, on);
                assert_eq!(bench.told(), read(says), "{when}: {version}");
            }
            bench.replace(STILL, at);
        }
        bench.install();
        assert_eq!(bench.note().0, line(&format!("\t{STILL}/{at}")));
    }
}

#[test]
fn a_copy_of_another_day_is_never_taken_for_the_runs_own() {
    for origin in origins() {
        let bench = Bench::new("completed-day", &origin, true);
        bench.blank();
        for at in [bench.at + 2 * DAY_SECONDS, bench.at - 2 * DAY_SECONDS] {
            bench.replace(STILL, at);
            assert!(!bench.complete());
            assert_eq!((bench.completed(), bench.told()), (line(""), read("1.0.0")));
        }
    }
}

#[test]
fn a_title_older_than_the_run_is_never_completed() {
    for origin in origins() {
        for (is_dated, cells) in [(true, String::new()), (false, format!("\t{STILL}/"))] {
            let bench = Bench::new("completed-before", &origin, is_dated);
            if is_dated {
                bench.blank();
            }
            // It may be the release before, installed that day.
            bench.replace(STILL, bench.at - 2 * HOUR);
            assert!(!bench.complete(), "{cells}");
            assert_eq!((bench.completed(), bench.told()), (line(&cells), read("1.0.0")));
        }
    }
}

#[test]
fn a_title_is_completed_only_when_number_and_time_are_read() {
    for origin in origins() {
        let bench = Bench::new("completed-parts", &origin, false);
        let numbered = line(&format!("\t{STILL}/"));
        assert!(!bench.complete(), "no time");
        assert_eq!(bench.completed(), numbered);
        bench.replace(number(1, 1), bench.at);
        assert!(bench.complete());
        assert_eq!(bench.note().0, numbered, "another copy, by the number that was read then");
        bench.rig.system.delete_title(TITLE, Media::Sd).unwrap();
        assert!(bench.complete());
        assert_eq!(bench.note().0, numbered, "no number");
        bench.rig.system.add_title(Title { id: TITLE, ..paddle(STILL) });
        assert!(bench.complete());
        assert_eq!(bench.note().0, line(&format!("\t{STILL}/{}/late", bench.at)));
        std::fs::remove_file(bench.rig.root.join(TMD)).unwrap();
        bench.blank();
        assert_eq!(bench.completed(), line(""), "no time once more");
    }
}

#[test]
fn nothing_is_completed_that_another_run_may_have_installed() {
    let bench = Bench::new("completed-others", &Origin::Table, true);
    bench.blank();
    let job = bench.rig.state.begin(Kind::Install.into(), 0, Reach::Anywhere);
    assert_eq!(bench.completed(), line(""), "an install is under way");
    drop(job);
    let (file, text) = (bench.rig.root.join(&STORE_FILE[1..]), bench.note().1);
    for cut in [line(""), line("").replace('=', "~")] {
        std::fs::write(&file, format!("{text}part\t\tOther\tb\tv2\t2026-05-01\t{}\n{cut}\n", bench.at)).unwrap();
        assert!(!bench.complete(), "{cut}");
        assert_eq!(bench.completed(), line(""), "{cut}");
    }
    std::fs::write(&file, text.replace(&line(""), &line("\t//stayed"))).unwrap();
    assert!(!bench.complete(), "an earlier release's");
    assert_eq!(bench.completed(), line("\t//stayed"));
    std::fs::write(&file, text).unwrap();
    assert!(bench.complete());
    assert_ne!(bench.note().0, line(""));
}

#[test]
fn a_ds_type_titles_record_holds_by_its_number_and_the_listed_day() {
    let title = |version: u16, installed: Option<u64>| Title {
        id: DS_TYPE,
        media: Some(Media::Nand),
        installed,
        ..paddle(version)
    };
    let (own, later) = (Some(LATE + 60), Some(LATE + 2 * DAY_SECONDS));
    for origin in origins() {
        let card = Card::new("completed-ds-type", &[]);
        let (sd, system) = (Storages::new(Arc::new(HostFs::new(&card.root).unwrap())), HostSystem::default());
        system.add_title(title(256, None));
        let release = Release { ids: vec![DS_TYPE], ..app("Paddle", NEWER.0, NEWER.1) };
        let holds = |stamp: Stamp, now: Title| {
            let mut placed = Placed::default();
            placed.land_title(DS_TYPE, stamp);
            card.keep(note::Installed { placed, ..run(&origin, NEWEST) });
            let before = std::fs::read(card.root.join(&STORE_FILE[1..])).unwrap();
            assert!(!NotedApps::read(&sd, &[]).is_partial());
            let state = State::new(Settings::default());
            Notes::default().complete(&sd, &system, &state).unwrap();
            assert_eq!(std::fs::read(card.root.join(&STORE_FILE[1..])).unwrap(), before);
            let says: Told = card.told(&origin, &release, &[now]);
            says == told(Shown::Update, NEWEST.0, Source::Record)
        };
        let numbered = Stamp::read(&sd, &system, DS_TYPE);
        assert_eq!(numbered, Stamp { number: Some(256), ..Stamp::default() });
        let each = [title(256, None), title(256, own), title(256, later), title(512, None), title(512, own)];
        assert_eq!(each.clone().map(|now| holds(numbered, now)), [true, true, false, false, false], "{origin:?}");
        assert_eq!(each.map(|now| holds(Stamp::default(), now)), [true, true, false, true, true], "{origin:?}");
    }
}
