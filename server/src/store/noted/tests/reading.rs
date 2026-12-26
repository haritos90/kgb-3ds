//! What is read of an app beside its note.

use super::*;
use crate::catalog::Class;
use crate::firm::{FirmFile, Luma};
use crate::homebrew::known;
use crate::store::note::Stamp;
use crate::time::DAY_SECONDS;

pub(super) const NEWEST: (&str, &str) = ("v5.3.0", "2026-05-01");
pub(super) const OLDER: (&str, &str) = ("v5.2.0", "2026-04-01");
pub(super) const NEWER: (&str, &str) = ("v5.4.0", "2026-06-01");

/// How an app stands, its version, and what tells each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Told {
    pub standing: Shown,
    pub version: Option<String>,
    pub source: Source,
    pub judge: Source,
}

impl Told {
    /// What is told of the app at `at`, if here.
    pub fn of(apps: &Apps, at: u16) -> Option<Told> {
        let app = apps.app(at).unwrap();
        let found = app.found?;
        Some(Told { standing: app.standing, version: found.version.clone(), source: found.source, judge: found.judge })
    }
}

/// All told by `source`.
pub(super) fn told(standing: Shown, version: &str, source: Source) -> Told {
    let version = Some(version).filter(|version| !version.is_empty()).map(Into::into);
    Told { standing, version, source, judge: source }
}

/// The same, its standing by the record.
pub(super) fn judged(standing: Shown, version: &str, source: Source) -> Told {
    Told { judge: Source::Record, ..told(standing, version, source) }
}

pub(super) const fn number(major: u16, minor: u16) -> u16 {
    major << 10 | minor << 4
}

/// Paddle's newest release; the table may tell its package's number.
pub(super) fn listed(packed: Option<u16>) -> Release {
    Release { ids: vec![0xF_A001], packed, ..app("Paddle", NEWEST.0, NEWEST.1) }
}

/// A run of Paddle at `LATE` that installed its title.
pub(super) fn run(origin: &Origin, (version, released): (&str, &str)) -> note::Installed {
    let mut placed = Placed::default();
    placed.add_title(PADDLE);
    note::Installed {
        origin: origin.clone(),
        app: "Paddle".into(),
        script: "a".into(),
        version: version.into(),
        released: released.into(),
        when: LATE,
        placed,
        ..note::Installed::default()
    }
}

impl Card {
    /// What is told of the only one of `releases`.
    pub(super) fn told(&self, origin: &Origin, release: &Release, titles: &[Title]) -> Told {
        Told::of(&self.apps_of(origin, std::slice::from_ref(release), titles), 0).unwrap()
    }
}

/// Paddle on its own card.
struct Paddle<'a> {
    card: &'a str,
    origin: &'a Origin,
    release: &'a Release,
}

impl Paddle<'_> {
    /// Told after a run of `noted`, its title installed `later`.
    fn after(&self, noted: (&str, &str), version: u16, later: u64) -> Told {
        let card = Card::new(self.card, &[]);
        card.keep(run(self.origin, noted));
        card.told(self.origin, self.release, &[Title { installed: Some(LATE + later), ..paddle(version) }])
    }
}

#[test]
fn a_number_that_tells_the_version_wins_over_any_note() {
    let release = listed(Some(number(5, 3)));
    let paddle = Paddle { card: "reading-number", origin: &Origin::Table, release: &release };
    let of = |noted, version| paddle.after(noted, version, 60);
    for noted in [OLDER, NEWEST, NEWER] {
        assert_eq!(of(noted, number(5, 2)), told(Shown::Update, "5.2.0", Source::Title), "{noted:?}");
        assert_eq!(of(noted, number(5, 3)), told(Shown::Installed, "5.3.0", Source::Title), "{noted:?}");
    }
    assert_eq!(of(NEWEST, number(5, 4)), told(Shown::Installed, "5.4.0", Source::Title));
    assert_eq!(of(NEWER, number(5, 4)), told(Shown::Ahead, "5.4.0", Source::Title));
}

#[test]
fn without_a_packages_number_a_title_tells_what_agrees_or_is_the_newest() {
    for origin in origins() {
        let paddle = Paddle { card: "reading-name", origin: &origin, release: &listed(None) };
        let of = |noted, version| paddle.after(noted, version, 60);
        assert_eq!(of(OLDER, number(5, 2)), told(Shown::Update, "5.2.0", Source::Title));
        for noted in [OLDER, NEWEST, NEWER] {
            assert_eq!(of(noted, number(5, 3)), told(Shown::Installed, "5.3.0", Source::Title), "{noted:?}");
        }
        // A build may number itself above every release.
        assert_eq!(of(OLDER, number(5, 4)), told(Shown::Update, "v5.2.0", Source::Record));
        assert_eq!(of(NEWEST, number(5, 4)), told(Shown::Installed, "v5.3.0", Source::Record));
        assert_eq!(paddle.after(OLDER, number(5, 4), 2 * DAY_SECONDS), told(Shown::Installed, "5.4.0", Source::Title));
    }
}

#[test]
fn one_number_tells_little_of_an_app_with_several_packages() {
    let named = |called: &[&str]| Release {
        called: called.iter().map(ToString::to_string).collect(),
        ..listed(Some(number(5, 3)))
    };
    let linked = Release { ids: vec![0xF_A001, 0xF_A002], ..named(&["Paddle"]) };
    for release in [named(&["Paddle", "Paddle Link"]), linked] {
        let paddle = Paddle { card: "reading-packages", origin: &Origin::Table, release: &release };
        let of = |noted, version| paddle.after(noted, version, 60);
        for version in [number(1, 0), number(6, 0)] {
            assert_eq!(of(NEWEST, version), told(Shown::Installed, "v5.3.0", Source::Record), "{version}");
            assert_eq!(of(OLDER, version), told(Shown::Update, "v5.2.0", Source::Record), "{version}");
        }
        assert_eq!(of(OLDER, number(5, 3)), told(Shown::Installed, "5.3.0", Source::Title));
    }
}

#[test]
fn a_number_no_release_raises_asks_for_no_update_forever() {
    for origin in origins() {
        let paddle = Paddle { card: "reading-unmoved", origin: &origin, release: &listed(None) };
        let of = |noted, later| paddle.after(noted, number(1, 0), later);
        assert_eq!(of(NEWEST, 60), told(Shown::Installed, "v5.3.0", Source::Record));
        assert_eq!(of(OLDER, 60), told(Shown::Update, "v5.2.0", Source::Record));
        assert_eq!(of(NEWEST, 2 * DAY_SECONDS), told(Shown::Update, "1.0.0", Source::Title), "replaced since");
    }
}

#[test]
fn a_noted_titles_time_is_read_anew_from_its_folder() {
    let console = "Nintendo 3DS/0123456789abcdef0123456789abcdef/00000000000000000000000000000000";
    let menu = Title { id: TWILIGHT_TITLE, media: Some(Media::Nand), ..paddle(0) };
    for title in [paddle(0), menu] {
        // The kept list still has the time of KGB's copy.
        let title = Title { installed: Some(LATE), ..title };
        let release = Release { ids: vec![title.id], ..listed(None) };
        for origin in origins() {
            let after = |later: u64| {
                let card = Card::new("reading-anew", &[]);
                let mut placed = Placed::default();
                placed.add_title(title.id);
                card.keep(note::Installed { placed, ..run(&origin, NEWEST) });
                let folder = if title.id == PADDLE {
                    card.root.join(console).join("title/00040000/0fa00100/content")
                } else {
                    card.twl.join("title/00030004/53524c41/content")
                };
                std::fs::create_dir_all(&folder).unwrap();
                let tmd = std::fs::File::create(folder.join("00000000.tmd")).unwrap();
                tmd.set_modified(UNIX_EPOCH + Duration::from_secs(LATE + later)).unwrap();
                card.told(&origin, &release, std::slice::from_ref(&title))
            };
            assert_eq!(after(60), told(Shown::Installed, "v5.3.0", Source::Record), "{origin:?} {:X}", title.id);
            assert_eq!(after(2 * DAY_SECONDS), told(Shown::Installed, "", Source::Title), "{origin:?} {:X}", title.id);
        }
    }
}

#[test]
fn where_no_number_tells_the_note_does_until_the_title_is_replaced() {
    let (shared, zero) = (listed(Some(number(1, 0))), listed(None));
    for (release, version, unnoted) in [(&shared, number(1, 0), Shown::Installed), (&zero, 0, Shown::Installed)] {
        let paddle = Paddle { card: "reading-untold", origin: &Origin::Table, release };
        let of = |noted, later| paddle.after(noted, version, later);
        assert_eq!(of(OLDER, 60), told(Shown::Update, "v5.2.0", Source::Record));
        assert_eq!(of(NEWEST, 60), told(Shown::Installed, "v5.3.0", Source::Record));
        assert_eq!(of(NEWER, 60), told(Shown::Ahead, "v5.4.0", Source::Record));
        assert_eq!(of(OLDER, 2 * DAY_SECONDS), told(unnoted, "", Source::Title), "replaced since");
    }
}

#[test]
fn a_title_the_table_does_not_name_is_told_by_itself_once_replaced() {
    for origin in origins() {
        let release = app("Paddle", NEWEST.0, NEWEST.1);
        let paddle = Paddle { card: "reading-unnamed", origin: &origin, release: &release };
        let of = |later| paddle.after(OLDER, number(5, 3), later);
        assert_eq!(of(60), told(Shown::Installed, "5.3.0", Source::Title));
        assert_eq!(of(2 * DAY_SECONDS), told(Shown::Installed, "5.3.0", Source::Title));
    }
}

#[test]
fn an_added_stores_title_that_passes_for_a_game_is_read_too() {
    const KART_LISTED: u64 = 0x0004_0000_0003_0600;
    let origin = StoreId::of(LINK).origin();
    let of = |noted, version, on| {
        let card = Card::new("reading-outside", &[]);
        let mut placed = Placed::default();
        placed.add_title(KART_LISTED);
        card.keep(note::Installed { placed, ..run(&origin, noted) });
        let title = Title { id: KART_LISTED, installed: Some(on), ..paddle(version) };
        assert_ne!(known_families(vec![title.clone()])[0].class, Class::Homebrew);
        card.told(&origin, &app("Paddle", NEWEST.0, NEWEST.1), &[title])
    };
    assert_eq!(of(OLDER, number(5, 3), LATE + 60), told(Shown::Installed, "5.3.0", Source::Title));
    assert_eq!(of(NEWEST, number(5, 2), LATE + 2 * DAY_SECONDS), told(Shown::Update, "5.2.0", Source::Title));
    assert_eq!(of(OLDER, number(1, 0), LATE + 60), told(Shown::Update, "v5.2.0", Source::Record));
}

#[test]
fn a_changed_file_ends_what_the_note_says_of_it() {
    let path = "/3ds/Relay.3dsx";
    let release = app("Relay", NEWEST.0, NEWEST.1);
    let mut card = Card::new("reading-file", &[(path, LATE)]);
    card.note(Origin::Table, "Relay", OLDER.0, OLDER.1, card.placed(path));
    assert_eq!(card.told(&Origin::Table, &release, &[]), told(Shown::Update, "v5.2.0", Source::Record));
    let changed = std::fs::File::create(card.root.join(&path[1..])).unwrap();
    changed.set_modified(UNIX_EPOCH + Duration::from_secs(LATE + 60)).unwrap();
    card.files[0].written = Some(LATE + 60);
    assert_eq!(card.told(&Origin::Table, &release, &[]), told(Shown::Installed, "", Source::File));
}

#[test]
fn a_firm_that_carries_its_version_tells_it() {
    let path = "/luma/payloads/GodMode9.firm";
    let release = app("GodMode9", NEWEST.0, NEWEST.1);
    let build = |version: &str| {
        let file =
            FirmFile { path: path.into(), title: "GodMode9".into(), version: version.into(), ..FirmFile::default() };
        Card { firms: vec![Firm::File(file)], ..Card::new("reading-firm", &[(path, LATE)]) }
    };
    for (version, standing) in [("v5.2.0", Shown::Update), ("v5.3.0", Shown::Installed)] {
        let card = build(version);
        card.note(Origin::Table, "GodMode9", OLDER.0, OLDER.1, card.placed(path));
        assert_eq!(card.told(&Origin::Table, &release, &[]), told(standing, &version[1..], Source::File));
    }
}

#[test]
fn a_build_that_lags_behind_its_release_asks_for_no_update_forever() {
    let (payload, settings) = ("/luma/payloads/GodMode9.firm", known::TWILIGHT_VERSION.0);
    let file =
        FirmFile { path: payload.into(), title: "GodMode9".into(), version: "v5.2.9".into(), ..FirmFile::default() };
    let menu = Title { id: TWILIGHT_TITLE, media: Some(Media::Nand), installed: Some(LATE), ..paddle(0) };
    let cases =
        [("GodMode9", payload, vec![Firm::File(file)], None), ("TWiLight Menu++", settings, vec![], Some(menu))];
    for (name, path, firms, title) in cases {
        let release = Release { ids: title.iter().map(|title| title.id).collect(), ..app(name, NEWEST.0, NEWEST.1) };
        let card = Card { firms, ..Card::new("reading-lagging", &[(path, LATE)]) };
        let write = |seconds: u64| {
            std::fs::write(card.root.join(&path[1..]), b"\0v5.2.9\0").unwrap();
            let file = std::fs::File::options().write(true).open(card.root.join(&path[1..])).unwrap();
            file.set_modified(UNIX_EPOCH + Duration::from_secs(seconds)).unwrap();
        };
        let titles: Vec<Title> = title.into_iter().collect();
        write(LATE);
        let mut placed = card.placed(path);
        titles.iter().for_each(|title| placed.add_title(title.id));
        let run = note::Installed { app: name.into(), placed, ..run(&Origin::Table, NEWEST) };
        card.keep(run);
        let lagging = judged(Shown::Installed, "5.2.9", Source::File);
        assert_eq!(card.told(&Origin::Table, &release, &titles), lagging, "{name}");
        // Installed twice at one release, then taken back.
        let note = card.root.join(&STORE_FILE[1..]);
        let (once, twice) = (format!("\t8/{LATE}"), format!("\t9/{LATE}\t\t8/{LATE}\tsame"));
        std::fs::write(&note, std::fs::read_to_string(&note).unwrap().replace(&once, &twice)).unwrap();
        assert_eq!(card.told(&Origin::Table, &release, &titles), lagging, "{name}: back");
        // Another file with the same words is another build.
        write(LATE + 60);
        assert_eq!(card.told(&Origin::Table, &release, &titles), told(Shown::Update, "5.2.9", Source::File), "{name}");
    }
}

#[test]
fn a_standing_that_a_number_tells_is_no_record_though_the_version_is() {
    // Every package says 1.0, whatever the release's name.
    let release = listed(Some(number(1, 0)));
    let paddle = Paddle { card: "reading-half", origin: &Origin::Table, release: &release };
    let of = |noted, version| paddle.after(noted, version, 60);
    let recorded = |standing, version| Told { judge: Source::Title, ..told(standing, version, Source::Record) };
    assert_eq!(of(NEWEST, number(1, 1)), recorded(Shown::Installed, "v5.3.0"));
    assert_eq!(of(OLDER, number(0, 9)), recorded(Shown::Update, "v5.2.0"));
    assert_eq!(of(OLDER, number(1, 1)), told(Shown::Installed, "", Source::Title), "the note is of another copy");
}

#[test]
fn a_firm_that_two_rows_name_is_the_noted_app_and_tells_its_version() {
    let path = "/luma/payloads/GodMode9.firm";
    let named = |name| Release { files: vec!["%FIRM%/GodMode9.firm".into()], ..app(name, NEWEST.0, NEWEST.1) };
    let releases = [named("GodMode9"), named("GodMode9 Fork")];
    let file =
        FirmFile { path: path.into(), title: "GodMode9".into(), version: "v5.2.0".into(), ..FirmFile::default() };
    let card = Card { firms: vec![Firm::File(file)], ..Card::new("reading-shared", &[(path, LATE)]) };
    assert_eq!(card.standings(&releases, &[]).0, [(Shown::Absent, 0); 2]);
    card.note(Origin::Table, "GodMode9", OLDER.0, OLDER.1, card.placed(path));
    assert_eq!(card.standings(&releases, &[]).0, [(Shown::Update, 1), (Shown::Absent, 0)]);
}

#[test]
fn a_release_without_a_number_leaves_a_files_version_unsure() {
    let nightly = ("nightly-9", "2026-05-01");
    let [payload, boot] = ["/luma/payloads/GodMode9.firm", "/boot.firm"];
    let file =
        FirmFile { path: payload.into(), title: "GodMode9".into(), version: "v5.2.0".into(), ..FirmFile::default() };
    let luma = Luma { name: "Luma3DS".into(), version: Version { major: 5, minor: 2, micro: 0 }, ..Luma::default() };
    for (name, path, firm) in [("GodMode9", payload, Firm::File(file)), ("Luma3DS", boot, Firm::Luma(luma))] {
        let release = Release { files: vec![path.into()], ..app(name, nightly.0, nightly.1) };
        let of = |(version, released): (&str, &str)| {
            let card = Card { firms: vec![firm.clone()], ..Card::new("reading-nightly", &[(path, LATE)]) };
            card.note(Origin::Table, name, version, released, card.placed(path));
            card.told(&Origin::Table, &release, &[])
        };
        assert_eq!(of(("nightly-8", "2026-04-01")), told(Shown::Update, "nightly-8", Source::Record), "{name}");
        assert_eq!(of(nightly), told(Shown::Installed, "nightly-9", Source::Record), "{name}");
    }
}

#[test]
fn a_placed_luma_stands_by_its_note_until_it_runs() {
    let path = "/boot.firm";
    let release = Release { files: vec![path.into()], ..app("Luma3DS", NEWEST.0, NEWEST.1) };
    let running = |minor: u32| {
        let luma = Luma { name: "Luma3DS".into(), version: Version { major: 5, minor, micro: 0 }, ..Luma::default() };
        let card = Card { firms: vec![Firm::Luma(luma)], ..Card::new("reading-luma", &[(path, LATE)]) };
        card.note(Origin::Table, "Luma3DS", NEWEST.0, NEWEST.1, card.placed(path));
        card.told(&Origin::Table, &release, &[])
    };
    assert_eq!(running(2), told(Shown::Installed, "v5.3.0", Source::Record));
    assert_eq!(running(3), told(Shown::Installed, "5.3.0", Source::File));
    assert_eq!(running(4), told(Shown::Installed, "5.4.0", Source::File));
}

#[test]
fn a_launcher_is_told_by_its_listed_hash_alone() {
    for (noted, standing) in [(OLDER, Shown::Update), (NEWEST, Shown::Installed)] {
        let card = Card::new("reading-launcher", &[("/boot.3dsx", LATE)]);
        std::fs::write(card.root.join("boot.3dsx"), program_by("", "Homebrew Menu v5.1.0", 0)).unwrap();
        card.note(Origin::Table, "3ds-hbmenu", noted.0, noted.1, card.placed("/boot.3dsx"));
        let hash = hex(&digest_of(&card.fs, "/boot.3dsx").unwrap());
        let of = |launcher: &str| {
            let files = vec!["/boot.3dsx".into()];
            let row = Release { files, launcher: launcher.into(), ..app("3ds-hbmenu", NEWEST.0, NEWEST.1) };
            card.told(&Origin::Table, &row, &[])
        };
        assert_eq!(of(&hash[..32]), told(Shown::Installed, "v5.1.0", Source::File));
        for unsure in ["0".repeat(32), String::new()] {
            assert_eq!(of(&unsure), told(standing, noted.0, Source::Record), "{unsure:?}");
        }
    }
}

#[test]
fn a_title_installed_anew_is_another_look_at_what_is_here() {
    let here = |on: u64| {
        let titles = known_families(vec![Title { installed: Some(on), ..paddle(number(5, 3)) }]);
        Here::of(&rows(titles, Vec::new(), &[], &[], &[], Order::default()), &NotedApps::default())
    };
    assert!(here(LATE) == here(LATE) && here(LATE) != here(LATE + DAY_SECONDS));
}

#[test]
fn every_added_store_goes_by_one_reading_of_the_titles_times() {
    let (card, origin) = (Card::new("reading-once", &[]), StoreId::of(LINK).origin());
    card.keep(run(&origin, NEWEST));
    let folder =
        "Nintendo 3DS/0123456789abcdef0123456789abcdef/00000000000000000000000000000000/title/00040000/0fa00100";
    let content = card.root.join(folder).join("content");
    std::fs::create_dir_all(&content).unwrap();
    let here = |on: u64| {
        let tmd = std::fs::File::create(content.join("00000000.tmd")).unwrap();
        tmd.set_modified(UNIX_EPOCH + Duration::from_secs(on)).unwrap();
        // The kept list lags behind the folder.
        card.here(&[Title { installed: Some(LATE), ..paddle(number(1, 0)) }], &[])
    };
    let stands = |here: &Here| card.added_by(here, &[listed(None)], &[]).app(0).unwrap().standing;
    let first = here(LATE);
    assert!(first.eq(&here(LATE)));
    let later = here(LATE + 2 * DAY_SECONDS);
    assert!(later.ne(&first));
    // The title of the first is another by now.
    assert_eq!([stands(&first), stands(&later)], [Shown::Installed, Shown::Update]);
    // KGB then installed it anew: that copy is looked up.
    let mut placed = Placed::default();
    let (number, installed) = (Some(number(1, 0)), Some(LATE + 2 * DAY_SECONDS));
    placed.land_title(PADDLE, Stamp { number, installed, ..Stamp::default() });
    card.keep(note::Installed { placed, ..run(&origin, NEWEST) });
    assert_eq!([stands(&first), stands(&later)], [Shown::Installed; 2]);
}
