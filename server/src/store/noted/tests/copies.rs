//! Several copies of one app, and which of them speaks.

use super::reading::{NEWEST, OLDER, Told, listed, number, run, told};
use super::*;
use crate::firm::{FirmFile, Luma};
use crate::homebrew::known;
use crate::store::note::{Came, Stamp};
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
fn a_title_updated_by_other_means_is_read_beside_a_file_as_left() {
    let path = "/3ds/Paddle.3dsx";
    for origin in origins() {
        // A list may not name its script's title.
        let unnamed = Release { ids: Vec::new(), ..listed(None) };
        let of = |release: &Release, on: u64| {
            let card = Card::new("copies-updated", &[(path, LATE)]);
            let mut placed = card.placed(path);
            let stamp = Stamp { number: Some(number(5, 2)), installed: Some(LATE + 5), ..Stamp::default() };
            placed.land_title(PADDLE, stamp);
            card.keep(note::Installed { placed, ..run(&origin, OLDER) });
            card.told(&origin, release, &[Title { installed: Some(on), ..paddle(number(5, 3)) }])
        };
        let named = listed(Some(number(5, 3)));
        // The clock may have been ahead as KGB installed it.
        for on in [LATE + 60, LATE + 2 * DAY_SECONDS, LATE - 60, EARLY] {
            for release in [&named, &unnamed] {
                assert_eq!(of(release, on), told(Shown::Installed, "5.3.0", Source::Title), "{origin:?} {on}");
            }
        }
    }
}

#[test]
fn an_older_copy_put_back_offers_its_update_beside_a_file() {
    let path = "/3ds/Paddle.3dsx";
    for origin in origins() {
        let card = Card::new("copies-restored", &[(path, LATE)]);
        let mut placed = card.placed(path);
        let stamp = Stamp { number: Some(number(5, 3)), installed: Some(LATE + 5), ..Stamp::default() };
        placed.land_title(PADDLE, stamp);
        card.keep(note::Installed { placed, ..run(&origin, NEWEST) });
        let restored = Title { installed: Some(EARLY), ..paddle(number(5, 2)) };
        assert_eq!(
            card.told(&origin, &listed(None), &[restored]),
            told(Shown::Update, "5.2.0", Source::Title),
            "{origin:?}"
        );
    }
}

#[test]
fn a_title_that_stayed_is_known_after_the_clock_was_set_back() {
    let path = "/3ds/Paddle.3dsx";
    for origin in origins() {
        let card = Card::new("copies-clock", &[(path, LATE)]);
        let on = LATE + 30 * DAY_SECONDS;
        let mut placed = Placed::default();
        placed.land_title(PADDLE, Stamp { number: Some(number(5, 2)), installed: Some(on), ..Stamp::default() });
        card.keep(note::Installed { placed, when: on, ..run(&origin, OLDER) });
        // The newest release's script places its file alone.
        card.keep(note::Installed { placed: card.placed(path), ..run(&origin, NEWEST) });
        let of = |version, on| card.told(&origin, &listed(None), &[Title { installed: Some(on), ..paddle(version) }]);
        assert_eq!(of(number(5, 2), on), told(Shown::Installed, NEWEST.0, Source::Record), "{origin:?}");
        assert_eq!(of(number(5, 2), on + 60), told(Shown::Update, "5.2.0", Source::Title), "{origin:?}");
        assert_eq!(of(number(5, 3), LATE - 60), told(Shown::Installed, "5.3.0", Source::Title), "{origin:?}");
    }
}

#[test]
fn twilight_updated_by_another_tool_tells_its_version_beside_an_old_file() {
    let (settings, old) = (known::TWILIGHT_VERSION.0, "/_nds/TWiLightMenu/old.nds");
    let release =
        Release { ids: vec![TWILIGHT_TITLE], files: Vec::new(), ..app("TWiLight Menu++", NEWEST.0, NEWEST.1) };
    // The console tells the title's time while NAND is open.
    for (number, on) in [(0, Some(LATE + 2 * DAY_SECONDS)), (1, None), (0, None)] {
        let card = Card::new("copies-twilight", &[(old, LATE)]);
        let mut placed = card.placed(old);
        placed.add_file(settings, false, crate::undo::Seen { size: 1, mtime: Some(LATE) });
        placed.land_title(TWILIGHT_TITLE, Stamp { number: Some(0), ..Stamp::default() });
        card.keep(note::Installed { app: release.name.clone(), placed, ..run(&Origin::Table, OLDER) });
        std::fs::write(card.root.join(&settings[1..]), b"\0v5.3.0\0").unwrap();
        let title = Title { id: TWILIGHT_TITLE, media: Some(Media::Nand), installed: on, ..paddle(number) };
        let says = card.told(&Origin::Table, &release, &[title]);
        assert_eq!(says, told(Shown::Installed, "5.3.0", Source::File), "{number} {on:?}");
    }
}

#[test]
fn of_two_scripts_the_older_release_speaks_unless_a_title_came_later() {
    const DAY: i64 = DAY_SECONDS as i64;
    let (path, own) = ("/3ds/Paddle.3dsx", 60);
    let title = |standing| told(standing, "5.2.0", Source::Title);
    let file = |noted: (&str, &str)| {
        told(if noted == NEWEST { Shown::Installed } else { Shown::Update }, noted.0, Source::Record)
    };
    // The title's run and time, the file's and its start.
    let cases = [
        (OLDER, own, NEWEST, 10 * DAY, title(Shown::Update)),
        (OLDER, own, NEWEST, -10 * DAY, title(Shown::Update)),
        (NEWEST, own, OLDER, 10 * DAY, file(OLDER)),
        (NEWEST, own, OLDER, -10 * DAY, file(OLDER)),
        // Replaced between the two runs, then after both.
        (OLDER, 5 * DAY, NEWEST, 10 * DAY, file(NEWEST)),
        (NEWEST, 5 * DAY, OLDER, 10 * DAY, file(OLDER)),
        (OLDER, 12 * DAY, NEWEST, 10 * DAY, title(Shown::Update)),
        (NEWEST, 12 * DAY, OLDER, 10 * DAY, title(Shown::Update)),
        (OLDER, 5 * DAY, NEWEST, -10 * DAY, title(Shown::Update)),
        (NEWEST, 5 * DAY, OLDER, -10 * DAY, title(Shown::Update)),
        // Another copy, with a time before its own run.
        (OLDER, -5 * DAY, NEWEST, 10 * DAY, file(NEWEST)),
        (OLDER, -5 * DAY, NEWEST, -10 * DAY, title(Shown::Update)),
        (NEWEST, -5 * DAY, OLDER, -10 * DAY, title(Shown::Update)),
        (NEWEST, -12 * DAY, OLDER, -10 * DAY, title(Shown::Update)),
    ];
    let after = |seconds: i64| LATE.checked_add_signed(seconds).unwrap();
    for origin in origins() {
        for (titled, on, filed, start, says) in &cases {
            let card = Card::new("copies-scripts", &[(path, after(*start))]);
            let mut placed = Placed::default();
            let stamp = Stamp { number: Some(number(5, 2)), installed: Some(after(own)), ..Stamp::default() };
            placed.land_title(PADDLE, stamp);
            card.keep(note::Installed { placed, ..run(&origin, *titled) });
            let (script, placed) = ("b".into(), card.placed(path));
            card.keep(note::Installed { script, placed, when: after(*start), ..run(&origin, *filed) });
            let now = Title { installed: Some(after(*on)), ..paddle(number(5, 2)) };
            let seen = card.told(&origin, &listed(Some(number(5, 3))), &[now]);
            assert_eq!(seen, *says, "{origin:?} {titled:?} {on} {filed:?} {start}");
        }
    }
}

#[test]
fn a_title_that_stayed_never_speaks_beside_the_releases_own() {
    let path = "/3ds/Paddle.3dsx";
    let left = Stamp { number: Some(number(5, 1)), installed: Some(LATE - DAY_SECONDS), came: Came::Stayed };
    let own = Stamp { number: Some(number(5, 3)), installed: Some(LATE + 60), ..Stamp::default() };
    let release = Release { ids: vec![0xF_A001, 0xF_A002], ..listed(None) };
    let (newest, record) =
        (told(Shown::Installed, "5.3.0", Source::Title), told(Shown::Installed, NEWEST.0, Source::Record));
    let stayed = told(Shown::Update, "5.1.0", Source::Title);
    // Its own title: as left, replaced, put back older, gone.
    let cases = [
        (Some(LATE + 60), true, &newest),
        (Some(LATE + 60), false, &newest),
        // As without a note: any title that is outdated counts.
        (Some(LATE + 2 * DAY_SECONDS), true, &stayed),
        (Some(LATE + 2 * DAY_SECONDS), false, &stayed),
        (Some(LATE - 60), true, &stayed),
        (None, true, &record),
        (None, false, &stayed),
    ];
    let later = Some(LATE + 2 * DAY_SECONDS);
    // A list that names neither: the later one is read.
    let unnamed = Release { ids: Vec::new(), ..release.clone() };
    let cases = cases.map(|(on, has_file, says)| (&release, on, has_file, says));
    let cases = cases.into_iter().chain([(&unnamed, later, true, &newest), (&unnamed, later, false, &newest)]);
    for (origin, (release, on, has_file, says)) in cases.flat_map(|case| origins().map(|origin| (origin, case))) {
        let card = Card::new("copies-stayed", &[(path, LATE)]);
        let mut placed = card.placed(path);
        placed.land_title(PADDLE, left);
        placed.land_title(LINKED, own);
        card.keep(note::Installed { placed, ..run(&origin, NEWEST) });
        let card = if has_file { card } else { Card { files: Vec::new(), ..card } };
        if !has_file {
            std::fs::remove_file(card.root.join(&path[1..])).unwrap();
        }
        let first = Title { installed: Some(LATE - DAY_SECONDS), ..paddle(number(5, 1)) };
        let linked = on.map(|on| Title { id: LINKED, installed: Some(on), ..paddle(number(5, 3)) });
        let titles: Vec<Title> = std::iter::once(first).chain(linked).collect();
        assert_eq!(card.told(&origin, release, &titles), *says, "{origin:?} {on:?} {has_file}");
    }
}

#[test]
fn the_copy_that_tells_comes_before_the_others() {
    let path = "/3ds/Paddle.3dsx";
    let (named, unnamed) = (listed(None), Release { ids: Vec::new(), ..listed(None) });
    let (title, file) = (Proof::Title(PADDLE), Proof::Scanned(path.into()));
    // As left, replaced, or from before the run.
    let cases = [
        (&named, LATE + 5, &title),
        (&named, LATE + 60, &title),
        (&unnamed, LATE + 60, &title),
        (&named, EARLY, &file),
        (&unnamed, EARLY, &file),
    ];
    for (origin, (release, on, first)) in cases.iter().flat_map(|case| origins().map(|origin| (origin, case))) {
        let card = Card::new("copies-first", &[(path, LATE)]);
        let came = if *on == EARLY { Came::Stayed } else { Came::Landed };
        let installed = Some(if *on == EARLY { EARLY } else { LATE + 5 });
        let mut placed = card.placed(path);
        placed.land_title(PADDLE, Stamp { number: Some(number(5, 2)), installed, came });
        card.keep(note::Installed { placed, ..run(&origin, OLDER) });
        let title = Title { installed: Some(*on), ..paddle(number(5, 2)) };
        let apps = card.apps_of(&origin, std::slice::from_ref(*release), &[title]);
        let place = apps.app(0).unwrap().found.unwrap().place().cloned();
        assert_eq!(place.as_ref(), Some(*first), "{origin:?} {on}");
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
fn a_copy_that_another_app_holds_tells_nothing_of_the_app() {
    let release = Release { ids: vec![0xF_A001, 0xF_A002], ..listed(None) };
    for (held, own, says) in [
        (number(5, 1), number(5, 3), told(Shown::Installed, "5.3.0", Source::Title)),
        (number(5, 3), number(5, 1), told(Shown::Update, "5.1.0", Source::Title)),
        (number(5, 3), number(5, 4), told(Shown::Installed, "5.4.0", Source::Title)),
    ] {
        let card = Card::new("copies-held", &[]);
        card.keep(note::Installed { app: "Lumen".into(), ..run(&StoreId::of(LINK).origin(), NEWEST) });
        let held = Title { installed: Some(LATE), ..paddle(held) };
        let titles = [held, Title { id: LINKED, installed: Some(LATE), ..paddle(own) }];
        let apps = card.apps(std::slice::from_ref(&release), &titles).0;
        assert_eq!(apps.app(0).unwrap().found.unwrap().proofs, [Proof::Title(LINKED)]);
        assert_eq!(Told::of(&apps, 0), Some(says));
    }
    // Nor can a held title speak over a file.
    let path = "/3ds/Paddle.3dsx";
    let card = Card::new("copies-held-file", &[(path, EARLY)]);
    card.keep(note::Installed { app: "Lumen".into(), ..run(&StoreId::of(LINK).origin(), NEWEST) });
    let held = Title { installed: Some(LATE), ..paddle(number(5, 3)) };
    let apps = card.apps(&[listed(None)], &[held]).0;
    assert_eq!(apps.app(0).unwrap().found.unwrap().proofs, [Proof::Scanned(path.into())]);
    assert_eq!(Told::of(&apps, 0), Some(told(Shown::Update, "", Source::File)));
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
