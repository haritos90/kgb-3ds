//! Several copies of one app, and which of them speaks.

use super::reading::{NEWEST, OLDER, Told, listed, number, run, told};
use super::*;
use crate::firm::{FirmFile, Luma};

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
fn the_noted_one_of_two_listed_titles_tells_for_the_app() {
    for origin in origins() {
        let release = Release { ids: vec![0xF_A001, 0xF_A002], ..listed(Some(number(5, 3))) };
        let of = |own: u16, other: u16| {
            let card = Card::new("copies-titles", &[]);
            card.keep(run(&origin, NEWEST));
            let linked = Title { id: LINKED, installed: Some(EARLY), ..paddle(other) };
            card.told(&origin, &release, &[linked, Title { installed: Some(LATE), ..paddle(own) }])
        };
        assert_eq!(of(number(5, 3), number(5, 2)), told(Shown::Installed, "5.3.0", Source::Title));
        assert_eq!(of(number(5, 2), number(5, 3)), told(Shown::Update, "5.2.0", Source::Title));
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
