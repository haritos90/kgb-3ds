//! Several copies of one app, and which of them speaks.

use super::reading::{NEWEST, OLDER, Told, listed, number, run, told};
use super::*;
use crate::firm::{FirmFile, Luma};
use crate::time::DAY_SECONDS;

const LINKED: u64 = PADDLE + 0x100;

fn firm(path: &str, version: &str) -> Firm {
    let (path, version) = (path.into(), version.into());
    Firm::File(FirmFile { path, title: "GodMode9".into(), version, ..FirmFile::default() })
}

#[test]
fn an_older_firm_beside_the_noted_one_asks_for_no_update_forever() {
    let (own, other) = ("/luma/payloads/GodMode9.firm", "/luma/payloads/START_GodMode9.firm");
    let release = app("GodMode9", NEWEST.0, NEWEST.1);
    let of = |noted: (&str, &str), (first, second): (&str, &str)| -> Told {
        let firms = vec![firm(other, second), firm(own, first)];
        let card = Card { firms, ..Card::new("copies-firm", &[(own, LATE), (other, EARLY)]) };
        card.note(Origin::Table, "GodMode9", noted.0, noted.1, card.placed(own));
        card.told(&Origin::Table, &release, &[])
    };
    assert_eq!(of(NEWEST, ("v5.3.0", "v5.2.0")), told(Shown::Installed, "5.3.0", Source::File));
    assert_eq!(of(OLDER, ("v5.2.0", "v5.3.0")), told(Shown::Update, "5.2.0", Source::File));
}

#[test]
fn an_older_title_beside_the_noted_file_asks_for_no_update_forever() {
    let path = "/3ds/Paddle.3dsx";
    for origin in origins() {
        for (packed, version) in [(Some(number(5, 3)), number(5, 2)), (None, number(1, 0)), (None, 0)] {
            let of = |noted: (&str, &str)| {
                let card = Card::new("copies-file", &[(path, LATE)]);
                card.note(origin.clone(), "Paddle", noted.0, noted.1, card.placed(path));
                let title = Title { installed: Some(EARLY), ..paddle(version) };
                let apps = card.apps_of(&origin, &[listed(packed)], &[title]);
                assert_eq!(apps.app(0).unwrap().found.unwrap().proofs.len(), 2, "both are of the app");
                card.told(&origin, &listed(packed), &[Title { installed: Some(EARLY), ..paddle(version) }])
            };
            assert_eq!(of(NEWEST), told(Shown::Installed, NEWEST.0, Source::Record), "{version}");
            assert_eq!(of(OLDER), told(Shown::Update, OLDER.0, Source::Record), "{version}");
        }
    }
}

#[test]
fn a_title_of_an_earlier_release_leaves_the_word_to_the_newest_ones_file() {
    let path = "/3ds/Paddle.3dsx";
    for origin in origins() {
        // Two days before, or the same day.
        for before in [2 * DAY_SECONDS, 60] {
            let of = |noted: (&str, &str)| {
                let card = Card::new("copies-left", &[(path, LATE)]);
                let first = run(&origin, ("v5.1.0", "2026-03-01"));
                card.keep(note::Installed { when: LATE - before, ..first });
                card.keep(note::Installed { placed: card.placed(path), ..run(&origin, noted) });
                let left = Title { installed: Some(LATE - before), ..paddle(number(5, 1)) };
                card.told(&origin, &listed(Some(number(5, 3))), &[left])
            };
            assert_eq!(of(NEWEST), told(Shown::Installed, NEWEST.0, Source::Record), "{origin:?} {before}");
            assert_eq!(of(OLDER), told(Shown::Update, OLDER.0, Source::Record), "{origin:?} {before}");
        }
    }
}

#[test]
fn a_copy_as_it_was_left_speaks_before_a_title_replaced_since() {
    let path = "/3ds/Paddle.3dsx";
    for origin in origins() {
        let card = Card::new("copies-replaced", &[(path, LATE)]);
        card.keep(run(&origin, OLDER));
        card.keep(note::Installed { script: "b".into(), placed: card.placed(path), ..run(&origin, NEWEST) });
        let of = |on: u64| {
            let title = Title { installed: Some(on), ..paddle(number(5, 2)) };
            card.told(&origin, &listed(Some(number(5, 3))), &[title])
        };
        assert_eq!(of(LATE), told(Shown::Update, "5.2.0", Source::Title), "the older of two that were left");
        let newest = told(Shown::Installed, NEWEST.0, Source::Record);
        assert_eq!(of(LATE + 2 * DAY_SECONDS), newest, "{origin:?}");
        std::fs::remove_file(card.root.join(&path[1..])).unwrap();
        let card = Card { files: Vec::new(), ..card };
        let title = Title { installed: Some(LATE + 2 * DAY_SECONDS), ..paddle(number(5, 2)) };
        let alone = card.told(&origin, &listed(Some(number(5, 3))), &[title]);
        assert_eq!(alone, told(Shown::Update, "5.2.0", Source::Title));
    }
}

#[test]
fn the_noted_one_of_two_listed_titles_tells_for_the_app() {
    for origin in origins() {
        let release = Release { ids: vec![0xF_A001, 0xF_A002], ..listed(Some(number(5, 3))) };
        let of = |noted: (&str, &str), own: u16, other: u16| {
            let card = Card::new("copies-titles", &[]);
            card.keep(run(&origin, noted));
            let linked = Title { id: LINKED, installed: Some(EARLY), ..paddle(other) };
            card.told(&origin, &release, &[linked, Title { installed: Some(LATE), ..paddle(own) }])
        };
        assert_eq!(of(NEWEST, number(5, 3), number(5, 2)), told(Shown::Installed, "5.3.0", Source::Title));
        assert_eq!(of(OLDER, number(5, 2), number(5, 3)), told(Shown::Update, "5.2.0", Source::Title));
    }
}

#[test]
fn a_payload_beside_the_running_luma_does_not_tell_for_it() {
    let path = "/boot.firm";
    let release = Release { files: vec![path.into()], ..app("Luma3DS", NEWEST.0, NEWEST.1) };
    let luma = Luma { name: "Luma3DS".into(), version: Version { major: 5, minor: 3, micro: 0 }, ..Luma::default() };
    let old = FirmFile {
        path: "/luma/payloads/Luma3DS.firm".into(),
        title: "Luma3DS".into(),
        version: "v5.2.0".into(),
        ..FirmFile::default()
    };
    let firms = vec![Firm::Luma(luma), Firm::File(old)];
    let card = Card { firms, ..Card::new("copies-luma", &[(path, LATE)]) };
    card.note(Origin::Table, "Luma3DS", NEWEST.0, NEWEST.1, card.placed(path));
    assert_eq!(card.told(&Origin::Table, &release, &[]), told(Shown::Installed, "5.3.0", Source::File));
}

/// Paddle and a fork of it, which share an ID.
fn akin() -> [Release; 2] {
    let of = |name, version| Release { ids: vec![0xF_A001], ..app(name, version, NEWEST.1) };
    [of("Paddle", "v1.3.0"), of("Paddle Fork", NEWEST.0)]
}

fn titled(name: &str, version: u16, on: u64) -> Title {
    Title { name: name.into(), installed: Some(on), ..paddle(version) }
}

fn fork(origin: &Origin) -> note::Installed {
    note::Installed { app: "Paddle Fork".into(), ..run(origin, NEWEST) }
}

#[test]
fn a_title_that_is_another_apps_now_ends_the_note_of_the_first() {
    for origin in origins() {
        let of = |title: Title| {
            let card = Card::new("copies-akin", &[]);
            card.keep(fork(&origin));
            card.shown(&origin, &akin(), &[title])
        };
        let later = LATE + 2 * DAY_SECONDS;
        // An added store cannot tell two apps of one ID.
        let first = if origin.is_signed() { (Shown::Installed, 1) } else { (Shown::Absent, 0) };
        assert_eq!(of(titled("Paddle", number(1, 3), later)), [first, (Shown::Absent, 0)], "{origin:?}");
        // The fork's own title may carry the first one's name.
        let fork_alone = [(Shown::Absent, 0), (Shown::Installed, 1)];
        assert_eq!(of(titled("Paddle", number(5, 3), LATE + 60)), fork_alone, "{origin:?}");
        assert_eq!(of(titled("Paddle Fork", number(5, 3), later)), fork_alone, "{origin:?}");
    }
}

#[test]
fn a_title_of_a_strange_name_is_not_the_noted_app() {
    let named = |called: &str| Release { called: Box::new([called.into()]), ..listed(None) };
    let of = |on: u64| {
        let card = Card::new("copies-strange", &[]);
        card.keep(run(&Origin::Table, NEWEST));
        card.shown(&Origin::Table, &[named("Paddle")], &[titled("Lumen", number(1, 0), on)])
    };
    assert_eq!(of(LATE + 60), [(Shown::Installed, 1)]);
    assert_eq!(of(LATE + 2 * DAY_SECONDS), [(Shown::Absent, 0)]);
}

#[test]
fn a_signed_title_put_over_an_added_stores_is_the_signed_apps() {
    let [first, _] = akin();
    let store = StoreId::of(LINK).origin();
    for (on, is_signed) in [(LATE + 60, false), (LATE + 2 * DAY_SECONDS, true)] {
        let card = Card::new("copies-signed", &[]);
        card.keep(fork(&store));
        let titles = [titled("Paddle", number(1, 3), on)];
        let (apps, _) = card.apps(std::slice::from_ref(&first), &titles);
        assert_eq!(apps.app(0).unwrap().found.is_some(), is_signed);
        let added = [Release { ids: Vec::new(), ..akin()[1].clone() }];
        let shown = card.added(&added, &titles, std::slice::from_ref(&first)).app(0).unwrap().found.is_some();
        assert_eq!(shown, !is_signed);
    }
}
