use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use super::*;
use crate::bytes::hex;
use crate::card::{aside_path, dirs};
use crate::config::{Order, Settings};
use crate::firm::Firm;
use crate::homebrew::Releases;
use crate::homebrew::known::TWILIGHT_TITLE;
use crate::homebrew::tests::{app, published};
use crate::homebrew::update::digest_of;
use crate::host::{HostFs, HostSystem};
use crate::platform::{Media, Title};
use crate::sources;
use crate::state::{Kind, Reach, State};
use crate::storage::joined::Storages;
use crate::storage::{RELEASES_FILE, STORE_FILE, Storage};
use crate::store::homebrew::{Apps, View};
use crate::store::note::{Notes, Placed};
use crate::store::sources::Sources;
use crate::store::sources::identity::StoreId;
use crate::store::sources::standing::{Console, Here, owned};
use crate::store::unistore::tests::{honest, kept};
use crate::store::{Filter, Standing as Shown};
use crate::titles::found::Source;
use crate::titles::homebrew::HomebrewFile;
use crate::titles::homebrew::tests::program_by;
use crate::titles::known_families;
use crate::titles::ready::Readiness;
use crate::titles::rows::{outdated, rows};
use crate::titles::table::KeptTable;

mod complete;
mod copies;
mod exact;
mod reading;
mod stayed;
mod table;

/// 2026-11-20, after the releases here, and 2016-01-01.
const LATE: u64 = 1_795_132_800;
const EARLY: u64 = 1_451_606_400;
const PADDLE: u64 = 0x0004_0000_0FA0_0100;
const LINK: &str = "https://store.example.org/skins.unistore";

/// A card of `files` and their times, beside TWL NAND.
struct Card {
    root: PathBuf,
    twl: PathBuf,
    fs: Storages,
    files: Vec<HomebrewFile>,
    firms: Vec<Firm>,
}

impl Card {
    fn new(name: &str, files: &[(&str, u64)]) -> Card {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/noted-unit").join(name);
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
        for (path, written) in files {
            let at = root.join(&path[1..]);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            let time = UNIX_EPOCH + Duration::from_secs(*written);
            std::fs::File::create(&at).unwrap().set_modified(time).unwrap();
        }
        let of = |(path, written): &(&str, u64)| HomebrewFile {
            path: (*path).into(),
            size: 1,
            written: Some(*written),
            ..HomebrewFile::default()
        };
        let twl = root.join("3ds/kgb/twl");
        std::fs::create_dir_all(&twl).unwrap();
        let open = |path, storage| -> Arc<dyn Fs> { Arc::new(HostFs::new(path).unwrap().on(storage)) };
        let nand = Some(open(&twl, Storage::TwlNand));
        let fs = Storages::new(open(&root, Storage::Sd)).with_nand(None, nand);
        Card { fs, files: files.iter().map(of).collect(), firms: Vec::new(), root, twl }
    }

    /// The file at `path`, as a run placed it.
    fn placed(&self, path: &str) -> Placed {
        let mut placed = Placed::default();
        placed.add_file(path, false, crate::undo::Seen::of(&self.fs.stat(path).unwrap()));
        placed
    }

    /// Notes that `origin`'s `app` came in `version`, with `placed`.
    fn note(&self, origin: Origin, app: &str, version: &str, released: &str, placed: Placed) {
        self.note_script("a", origin, app, version, released, placed);
    }

    /// The same by the app's script `script`.
    fn note_script(&self, script: &str, origin: Origin, app: &str, version: &str, released: &str, placed: Placed) {
        let (app, script) = (app.into(), script.into());
        let (version, released) = (version.into(), released.into());
        self.keep(note::Installed { origin, app, script, version, released, placed, ..note::Installed::default() });
    }

    fn keep(&self, run: note::Installed) {
        Notes::default().add(&self.fs, &State::new(Settings::default()), run).unwrap();
    }

    /// The table's apps, and the Titles rows that are outdated.
    fn apps(&self, releases: &[Release], titles: &[Title]) -> (Apps, usize) {
        std::fs::write(self.root.join(&RELEASES_FILE[1..]), published(releases)).unwrap();
        let state = State::new(Settings::default());
        let job = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
        let table = KeptTable::read(&self.fs, &KeptTable::default(), 100, &job.transfer);
        let mut families = known_families(titles.to_vec());
        table.programs.apply(&mut families);
        sources::apply(&mut families, &sources::scan(&self.fs, &[], &job.transfer));
        let rows = rows(families, self.files.clone(), &self.firms, &[], releases, Order::default());
        let noted = NotedApps::read(&self.fs, &table.releases.releases);
        (Apps::noted(&table, &noted, &rows), outdated(&rows))
    }

    /// How `releases` stand, and the Titles rows that are outdated.
    fn standings(&self, releases: &[Release], titles: &[Title]) -> (Vec<(Shown, usize)>, usize) {
        let (apps, outdated) = self.apps(releases, titles);
        let of = |place| apps.app(place).map(|app| (app.standing, app.found.map_or(0, |found| found.proofs.len())));
        ((0..).map_while(of).collect(), outdated)
    }

    /// The apps of `releases` in the store of `origin`.
    fn apps_of(&self, origin: &Origin, releases: &[Release], titles: &[Title]) -> Apps {
        if origin.is_signed() { self.apps(releases, titles).0 } else { self.added(releases, titles, &[]) }
    }

    /// The apps of an added store, beside the `signed` ones.
    fn added(&self, releases: &[Release], titles: &[Title], signed: &[Release]) -> Apps {
        self.added_by(&self.here(titles, signed), releases, signed)
    }

    /// What one reading of the console tells every added store.
    fn here(&self, titles: &[Title], signed: &[Release]) -> Here {
        let rows = rows(known_families(titles.to_vec()), self.files.clone(), &[], &[], signed, Order::default());
        Here::of(&rows, &NotedApps::read(&self.fs, &[]))
    }

    /// The same apps by an earlier reading, `here`.
    fn added_by(&self, here: &Here, releases: &[Release], signed: &[Release]) -> Apps {
        let id = StoreId::of(LINK);
        let apps = kept(&self.fs, &paths::join(dirs::STORES, &format!("{id}.unistore")), releases.to_vec(), honest);
        let console = Console { fs: &self.fs, here, notes: &Noted::seen(&self.fs), signed };
        let state = State::new(Settings::default());
        let job = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
        let fs = Arc::new(HostFs::new(&self.root).unwrap());
        let sources = Sources::new(Arc::new(HostSystem::default()), fs, state.clone());
        Apps::added(&apps.releases, owned(&sources, id, &apps, &console, &job.transfer))
    }

    /// How `releases` stand in the store of `origin`.
    fn shown(&self, origin: &Origin, releases: &[Release], titles: &[Title]) -> Vec<(Shown, usize)> {
        let apps = self.apps_of(origin, releases, titles);
        let of = |place| apps.app(place).map(|app| (app.standing, app.found.map_or(0, |found| found.proofs.len())));
        (0..).map_while(of).collect()
    }
}

/// The signed table and an added store.
fn origins() -> [Origin; 2] {
    [Origin::Table, StoreId::of(LINK).origin()]
}

fn paddle(version: u16) -> Title {
    Title { id: PADDLE, media: Some(Media::Sd), size: 1, name: "Paddle".into(), version, ..Title::default() }
}

#[test]
fn the_copy_a_script_placed_decides_for_the_store_alone() {
    let (old, new) = ("/3ds/Relay.3dsx", "/3ds/relay/Relay.3dsx");
    let card = Card::new("copies", &[(old, EARLY), (new, LATE)]);
    let releases = [app("Relay", "v3", "2026-05-01")];
    assert_eq!(card.standings(&releases, &[]), (vec![(Shown::Update, 2)], 1));
    card.note(Origin::Table, "Relay", "v3", "2026-05-01", card.placed(new));
    assert_eq!(card.standings(&releases, &[]), (vec![(Shown::Installed, 2)], 1), "Titles counts each copy");
    // A power cut in the note's own save changes nothing.
    card.fs.rename(STORE_FILE, &aside_path(STORE_FILE)).unwrap();
    assert_eq!(card.standings(&releases, &[]).0, [(Shown::Installed, 2)]);
    // Once that copy is gone, the other speaks again.
    std::fs::remove_file(card.root.join(&new[1..])).unwrap();
    assert_eq!(card.standings(&releases, &[]).0[0].0, Shown::Update);
}

#[test]
fn a_noted_app_stands_by_the_version_its_note_gives() {
    let cases = [
        ("v2", "2026-04-01", Shown::Update),
        ("v3", "2026-05-01", Shown::Installed),
        ("v4", "2026-06-01", Shown::Ahead),
    ];
    for (version, released, standing) in cases {
        // The table names none of its files.
        let card = Card::new("versions", &[("/data/relay.bin", LATE)]);
        let releases = [app("Paddle", "v1", "2026-05-01"), app("Relay", "v3", "2026-05-01")];
        assert_eq!(card.standings(&releases, &[]).0, [(Shown::Absent, 0); 2]);
        card.note(Origin::Table, "Relay", version, released, card.placed("/data/relay.bin"));
        assert_eq!(card.standings(&releases, &[]).0, [(Shown::Absent, 0), (standing, 1)], "{version}");
        std::fs::remove_file(card.root.join("data/relay.bin")).unwrap();
        assert_eq!(card.standings(&releases, &[]).0, [(Shown::Absent, 0); 2]);
    }
}

#[test]
fn an_extra_never_speaks_for_the_program() {
    for origin in origins() {
        let (program, data, more) = ("/3ds/Relay.3dsx", "/data/relay.bin", "/data/more.bin");
        let card = Card::new("extra", &[(program, EARLY), (data, LATE), (more, LATE)]);
        let releases = [app("Relay", "v3", "2026-05-01")];
        let note = |script: &str, (version, released), path: &str| {
            card.note_script(script, origin.clone(), "Relay", version, released, card.placed(path));
        };
        let (old, new) = (("v2", "2026-04-01"), ("v3", "2026-05-01"));
        let shown = || card.shown(&origin, &releases, &[]);
        // The program came by hand: its own day tells.
        note("extra", new, data);
        assert_eq!(shown(), [(Shown::Update, 1)]);
        note("main", old, program);
        note("extra", new, data);
        assert_eq!(shown(), [(Shown::Update, 1)]);
        note("main", new, program);
        note("extra", old, data);
        assert_eq!(shown(), [(Shown::Installed, 1)]);
        // Without its program the app is not installed.
        std::fs::remove_file(card.root.join(&program[1..])).unwrap();
        let card = Card { files: Vec::new(), ..card };
        assert_eq!(card.shown(&origin, &releases, &[]), [(Shown::Absent, 0)]);
    }
}

#[test]
fn an_app_of_extras_alone_stands_by_its_oldest_one() {
    for origin in origins() {
        let (one, two) = ("/data/one.bin", "/data/two.bin");
        let card = Card::new("extras", &[(one, LATE), (two, LATE)]);
        let releases = [app("Relay", "v3", "2026-05-01")];
        card.note_script("one", origin.clone(), "Relay", "v2", "2026-04-01", card.placed(one));
        card.note_script("two", origin.clone(), "Relay", "v3", "2026-05-01", card.placed(two));
        assert_eq!(card.shown(&origin, &releases, &[]), [(Shown::Update, 1)]);
        std::fs::remove_file(card.root.join(&one[1..])).unwrap();
        assert_eq!(card.shown(&origin, &releases, &[]), [(Shown::Installed, 1)]);
    }
}

#[test]
fn a_program_whose_title_is_gone_leaves_data_that_proves_nothing() {
    for origin in origins() {
        let data = "/data/paddle.bin";
        let card = Card::new("title-data", &[(data, LATE)]);
        let releases = [Release { ids: vec![0xF_A001], ..app("Paddle", "v5.3.0", "2026-05-01") }];
        let mut placed = card.placed(data);
        placed.add_title(PADDLE);
        card.note(origin.clone(), "Paddle", "v5.3.0", "2026-05-01", placed);
        assert_eq!(card.shown(&origin, &releases, &[paddle(5 << 10 | 3 << 4)]), [(Shown::Installed, 1)]);
        assert_eq!(card.shown(&origin, &releases, &[]), [(Shown::Absent, 0)]);
    }
}

#[test]
fn a_note_hides_neither_a_missing_title_nor_missing_files() {
    let program = "/_nds/TWiLightMenu/main.srldr";
    let card = Card::new("ds-type", &[(program, LATE)]);
    let on_card = card.root.join(&program[1..]);
    std::fs::write(&on_card, vec![0; 20 << 10]).unwrap();
    let menu = Release {
        ids: vec![TWILIGHT_TITLE],
        files: vec![program.into()],
        ..app("TWiLight Menu++", "v27.25.1", "2026-05-01")
    };
    let releases = [menu];
    let title = Title { id: TWILIGHT_TITLE, media: Some(Media::Nand), name: "TWiLight Menu++".into(), ..paddle(0) };
    let readiness = |titles: &[Title]| {
        let (apps, _) = card.apps(&releases, titles);
        apps.app(0).unwrap().found.and_then(|found| found.readiness)
    };
    let states = |when: &str| {
        assert_eq!(readiness(std::slice::from_ref(&title)), Some(Readiness::Ready), "{when}");
        assert_eq!(readiness(&[]), Some(Readiness::NoTitle), "{when}");
    };
    states("no note");
    let mut placed = card.placed(program);
    placed.add_title(TWILIGHT_TITLE);
    card.note(Origin::Table, "TWiLight Menu++", "v27.25.1", "2026-05-01", placed);
    states("noted");
    std::fs::remove_file(on_card).unwrap();
    assert_eq!(readiness(&[title]), Some(Readiness::NoFiles));
    assert_eq!(readiness(&[]), None, "nothing of it is left");
}

#[test]
fn a_program_that_changed_since_the_run_tells_for_itself() {
    let path = "/3ds/Relay.3dsx";
    let releases = [app("Relay", "v3", "2026-05-01")];
    // Copied newer by hand, or put back older.
    for (version, released, now, standing) in
        [("v2", "2026-04-01", LATE, Shown::Installed), ("v3", "2026-05-01", EARLY, Shown::Update)]
    {
        let mut card = Card::new("changed", &[(path, 1_800_000_000)]);
        card.note(Origin::Table, "Relay", version, released, card.placed(path));
        std::fs::File::create(card.root.join(&path[1..]))
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(now))
            .unwrap();
        card.files[0].written = Some(now);
        assert_eq!(card.standings(&releases, &[]).0, [(standing, 1)], "{version}");
        // Nor is it another store's any more.
        std::fs::remove_file(card.root.join(&STORE_FILE[1..])).unwrap();
        let placed = {
            let mut placed = Placed::default();
            placed.add_file(path, false, crate::undo::Seen { size: 9, mtime: Some(now) });
            placed
        };
        card.note(Origin::Added("1".into()), "Relay", version, released, placed);
        assert_eq!(card.standings(&releases, &[]).0, [(standing, 1)], "{version}");
    }
}

#[test]
fn a_file_that_two_rows_name_is_the_app_the_note_tells() {
    let card = Card::new("shared", &[("/3ds/Relay.3dsx", LATE)]);
    let named = |name| Release { files: vec!["%3DSX%/Relay.3dsx".into()], ..app(name, "v3", "2026-05-01") };
    let releases = [named("Relay"), named("Relay Fork")];
    assert_eq!(card.standings(&releases, &[]).0, [(Shown::Absent, 0); 2]);
    card.note(Origin::Table, "Relay Fork", "v2", "2026-04-01", card.placed("/3ds/Relay.3dsx"));
    assert_eq!(card.standings(&releases, &[]).0, [(Shown::Absent, 0), (Shown::Update, 1)]);
}

#[test]
fn an_app_ahead_of_its_table_is_installed_and_no_update() {
    let card = Card::new("ahead", &[("/3ds/Relay.3dsx", EARLY)]);
    card.note(Origin::Table, "Relay", "v4", "2026-06-01", card.placed("/3ds/Relay.3dsx"));
    let releases = [app("Relay", "v3", "2026-05-01")];
    assert_eq!(card.standings(&releases, &[]).0, [(Shown::Ahead, 1)]);
    let releases = Releases { releases: releases.to_vec(), ..Releases::default() };
    let found = Installed {
        release: 0,
        proofs: Vec::new(),
        standing: Standing::Current,
        version: None,
        source: Source::File,
        judge: Source::File,
        is_shared: false,
        is_told: false,
        readiness: None,
    };
    let apps = Apps::new(&Arc::new(releases), 0, vec![found]).with_ahead(&[0]);
    let shown = |filter| apps.narrow(&View { filter, ..View::default() }).shown.len();
    assert_eq!((shown(Filter::Installed), shown(Filter::Updates)), (1, 0));
}

#[test]
fn the_listed_launcher_file_is_current_whatever_its_note_says() {
    let card = Card::new("launcher", &[("/boot.3dsx", LATE)]);
    std::fs::write(card.root.join("boot.3dsx"), program_by("", "Homebrew Menu v2.4.2", 0)).unwrap();
    card.note(Origin::Table, "3ds-hbmenu", "v2.4.3-b", "2026-04-01", card.placed("/boot.3dsx"));
    let hash = hex(&digest_of(&card.fs, "/boot.3dsx").unwrap());
    let stands = |launcher: &str| {
        let files = vec!["/boot.3dsx".into()];
        let row = Release { files, launcher: launcher.into(), ..app("3ds-hbmenu", "v2.4.3-c", "2026-05-01") };
        card.standings(&[row], &[]).0
    };
    assert_eq!(stands(&hash[..32]), [(Shown::Installed, 1)]);
    assert_eq!(stands(&"0".repeat(32)), [(Shown::Update, 1)]);
}

#[test]
fn a_title_updated_by_other_means_is_current() {
    for origin in origins() {
        let card = Card::new("title", &[]);
        let releases = [Release { ids: vec![0xF_A001], ..app("Paddle", "v5.3.0", "2026-05-01") }];
        let mut placed = Placed::default();
        placed.add_title(PADDLE);
        card.note(origin.clone(), "Paddle", "v5.2.0", "2026-04-01", placed);
        let [older, newer] = [(5 << 10) | (2 << 4), (5 << 10) | (3 << 4)];
        assert_eq!(card.shown(&origin, &releases, &[paddle(older)]), [(Shown::Update, 1)]);
        assert_eq!(card.shown(&origin, &releases, &[paddle(newer)]), [(Shown::Installed, 1)]);
        assert_eq!(card.shown(&origin, &releases, &[]), [(Shown::Absent, 0)]);
    }
}

#[test]
fn what_an_added_store_replaced_is_not_the_tables_app() {
    let path = "/3ds/Relay.3dsx";
    let card = Card::new("replaced", &[(path, LATE)]);
    let releases = [Release { ids: vec![0xF_A001], ..app("Relay", "v3", "2026-05-01") }];
    let titles = [paddle(0xFFFF)];
    assert_eq!(card.standings(&releases, &titles).0, [(Shown::Installed, 2)]);
    let mut placed = card.placed(path);
    card.note(Origin::Added("1".into()), "Relay", "v9", "2026-06-01", placed.clone());
    assert_eq!(card.standings(&releases, &titles).0, [(Shown::Installed, 1)]);
    placed.add_title(PADDLE);
    card.note(Origin::Added("1".into()), "Relay", "v9", "2026-06-01", placed);
    assert_eq!(card.standings(&releases, &titles).0, [(Shown::Absent, 0)]);
}
