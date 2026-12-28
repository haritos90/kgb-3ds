use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use super::*;
use crate::config::{Order, Settings};
use crate::files::tripwire::{Moment, Op, Snag};
use crate::firm::{Firm, FirmFile, Luma};
use crate::homebrew::known;
use crate::host::HostFs;
use crate::platform::{Media, Title};
use crate::state::{Kind, Reach, State};
use crate::titles::homebrew::tests::program_by;
use crate::titles::ready::Programs;
use crate::titles::rows::rows;
use crate::titles::{Family, known_families as families};
use crate::version::Version;

const PADDLE: u64 = 0x0004_0000_0FA0_0100;
const WIDE: u64 = 0x0004_0000_88B9_6200;
/// 2026-11-20, after every release here.
const LATE: u64 = 1_795_132_800;
/// 2016-01-01, before them.
const EARLY: u64 = 1_451_606_400;

fn release(name: &str, version: &str, ids: &[u64], files: &[&str]) -> Release {
    Release {
        name: name.into(),
        version: version.into(),
        released: "2026-05-01".into(),
        ids: ids.to_vec(),
        files: files.iter().map(ToString::to_string).collect(),
        ..Release::default()
    }
}

fn releases() -> Vec<Release> {
    vec![
        release("Paddle", "v5.3.0", &[0xF_A001], &["%3DSX%/Paddle.3dsx"]),
        release("Wide", "v1.0.4", &[0x88_B962], &[]),
        release("Relay", "v3", &[], &["%3DSX%/Relay.3dsx", "%NDS%/relay.nds"]),
        release("Folder", "v1", &[], &["%3DSX%/Folder/"]),
        release("Probe", "v1", &[], &["%FIRM%/probe.firm"]),
        release("Plugin", "v1", &[], &["/luma/plugins/default.3gx"]),
        release("Start", "v1", &[], &["/boot.3dsx"]),
        release("Luma3DS", "v13.5", &[], &["/boot.firm"]),
        release("GodMode9", "v2.2.3", &[], &["%FIRM%/GodMode9.firm"]),
        release("open_agb_firm", "beta_2026-05-01", &[], &["%FIRM%/open_agb_firm.firm"]),
        release("TWiLight Menu++", "v27.25.1", &[known::TWILIGHT_TITLE], &["/_nds/TWiLightMenu/main.srldr"]),
    ]
}

fn root(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/found-unit").join(name)
}

/// A card of `files` and their times; `/` ends folders.
fn card(name: &str, files: &[(&str, u64)]) -> HostFs {
    let root = root(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    for (path, written) in files {
        let at = root.join(path.trim_start_matches('/'));
        if path.ends_with('/') {
            std::fs::create_dir_all(&at).unwrap();
            continue;
        }
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        let file = std::fs::File::create(&at).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(*written)).unwrap();
    }
    HostFs::new(&root).unwrap()
}

fn title(id: u64, name: &str, version: u16) -> Title {
    Title { id, media: Some(Media::Sd), size: 1, name: name.into(), version, ..Title::default() }
}

fn homebrew(path: &str, written: u64) -> HomebrewFile {
    HomebrewFile { path: path.into(), size: 1, written: Some(written), ..HomebrewFile::default() }
}

fn placed(fs: &HostFs, releases: &[Release]) -> Placed {
    let state = State::new(Settings::default());
    let job = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    Placed::read(fs, releases, &Shared::of(releases), Launcher::read(fs, None).as_ref(), &job.transfer)
}

/// An app's name, its proofs, standing and version.
type Seen = (&'static str, Vec<Proof>, Standing, Option<&'static str>);

fn all(placed: &Placed, rows: &[Row], releases: &[Release], shared: &Shared) -> Vec<Installed> {
    found(placed, rows, releases, shared, &|_, _| true)
}

/// Checks what a card and its scans prove.
#[track_caller]
fn assert_found(fs: &HostFs, families: Vec<Family>, files: Vec<HomebrewFile>, firms: &[Firm], expected: &[Seen]) {
    let releases = releases();
    let listed = rows(families, files, firms, &[], &releases, Order::default());
    let found = all(&placed(fs, &releases), &listed, &releases, &Shared::of(&releases));
    let seen = found
        .iter()
        .map(|app| (releases[app.release].name.as_str(), app.proofs.clone(), app.standing, app.version.as_deref()));
    assert_eq!(seen.collect::<Vec<_>>(), expected);
}

fn path(path: &str) -> Vec<Proof> {
    vec![Proof::Path(path.into())]
}

#[test]
fn an_unlisted_title_or_file_finds_nothing() {
    let fs = card("none", &[("/3ds/unlisted.3dsx", LATE), ("/notes.txt", LATE)]);
    let titles = families(vec![title(0x0004_0000_0012_3400, "Unlisted", 0)]);
    assert_found(&fs, titles, vec![homebrew("/3ds/unlisted.3dsx", LATE)], &[], &[]);
}

#[test]
fn a_title_of_its_ids_is_compared_by_version() {
    let fs = card("by-id", &[]);
    let found = |version, standing, shown| {
        let titles = families(vec![title(PADDLE, "Paddle", version)]);
        assert_found(&fs, titles, Vec::new(), &[], &[("Paddle", vec![Proof::Title(PADDLE)], standing, Some(shown))]);
    };
    found(5 << 10 | 3 << 4, Standing::Current, "5.3.0");
    found(5 << 10 | 2 << 4, Standing::Outdated, "5.2.0");
    // The table may list every bit above the variation.
    let wide = families(vec![title(WIDE, "Wide", 1 << 10 | 4)]);
    assert_found(&fs, wide, Vec::new(), &[], &[("Wide", vec![Proof::Title(WIDE)], Standing::Current, Some("1.0.4"))]);
}

#[test]
fn a_title_counts_before_an_older_file_of_the_app() {
    let fs = card("both", &[]);
    let titles = families(vec![title(PADDLE, "Paddle", 5 << 10 | 3 << 4)]);
    let proofs = vec![Proof::Title(PADDLE), Proof::Scanned("/3ds/Paddle.3dsx".into())];
    let files = vec![homebrew("/3ds/Paddle.3dsx", EARLY)];
    assert_found(&fs, titles, files, &[], &[("Paddle", proofs, Standing::Current, Some("5.3.0"))]);
}

#[test]
fn of_two_titles_the_outdated_one_tells_the_version() {
    let releases = [release("Paddle", "v5.3.0", &[0xF_A001, 0xF_A002], &[])];
    let fs = card("two-titles", &[]);
    let told = |first: u16, second: u16| {
        let titles = families(vec![title(PADDLE, "Paddle", first), title(PADDLE + (1 << 8), "Paddle", second)]);
        let listed = rows(titles, Vec::new(), &[], &[], &releases, Order::default());
        let found = all(&placed(&fs, &releases), &listed, &releases, &Shared::of(&releases)).remove(0);
        (found.standing, found.version.unwrap())
    };
    let (newest, older, oldest) = (5 << 10 | 3 << 4, 5 << 10 | 2 << 4, 1 << 10);
    for (first, second) in [(newest, older), (older, newest)] {
        assert_eq!(told(first, second), (Standing::Outdated, "5.2.0".into()));
    }
    assert_eq!(told(newest, newest), (Standing::Current, "5.3.0".into()));
    assert_eq!(told(older, oldest), (Standing::Outdated, "5.2.0".into()));
}

#[test]
fn each_folder_word_leads_to_its_file_and_the_day_decides() {
    let named = [
        ("Relay", "/relay.nds", "/relay.nds"),
        ("Folder", "/3ds/Folder/", "/3ds/Folder"),
        ("Probe", "/luma/payloads/probe.firm", "/luma/payloads/probe.firm"),
        ("Plugin", "/luma/plugins/default.3gx", "/luma/plugins/default.3gx"),
        // The scan reads no `.3dsx` outside `/3ds`.
        ("Start", "/boot.3dsx", "/boot.3dsx"),
    ];
    for (name, file, shown) in named {
        let fs = card(name, &[(file, LATE)]);
        assert_found(&fs, Vec::new(), Vec::new(), &[], &[(name, path(shown), Standing::Current, None)]);
    }
    let fs = card("old", &[("/relay.nds", EARLY)]);
    assert_found(&fs, Vec::new(), Vec::new(), &[], &[("Relay", path("/relay.nds"), Standing::Outdated, None)]);
}

#[test]
fn a_scanned_file_is_found_in_its_own_folder() {
    let fs = card("scanned", &[("/3ds/Paddle/Paddle.3dsx", LATE)]);
    let proofs = vec![Proof::Scanned("/3ds/Paddle/Paddle.3dsx".into())];
    let files = vec![homebrew("/3ds/Paddle/Paddle.3dsx", LATE)];
    assert_found(&fs, Vec::new(), files, &[], &[("Paddle", proofs, Standing::Current, None)]);
}

#[test]
fn several_files_are_each_a_proof_and_an_old_one_counts() {
    let fs = card("several", &[("/relay.nds", EARLY), ("/3ds/Relay.3dsx", LATE)]);
    // The one that decides comes first.
    let proofs = vec![Proof::Path("/relay.nds".into()), Proof::Scanned("/3ds/Relay.3dsx".into())];
    let files = vec![homebrew("/3ds/Relay.3dsx", LATE)];
    assert_found(&fs, Vec::new(), files, &[], &[("Relay", proofs, Standing::Outdated, None)]);
}

/// Each app found, its proofs, and whether others name them.
fn seen(
    fs: &HostFs,
    titles: Vec<Family>,
    files: Vec<HomebrewFile>,
    releases: &[Release],
) -> Vec<(usize, Vec<Proof>, bool)> {
    let listed = rows(titles, files, &[], &[], releases, Order::default());
    let found = all(&placed(fs, releases), &listed, releases, &Shared::of(releases));
    found.into_iter().map(|app| (app.release, app.proofs, app.is_shared)).collect()
}

#[test]
fn a_shared_id_finds_the_app_of_its_row_and_a_shared_file_name_proves_none() {
    let releases = [
        release("Paddle", "v1.0.0", &[0xF_A001], &["%3DSX%/game.3dsx"]),
        release("Paddle Two", "v2.0.0", &[0xF_A001], &["%3DSX%/Two/GAME.3dsx"]),
    ];
    let fs = card("shared-name", &[]);
    let file = || vec![homebrew("/3ds/game.3dsx", LATE)];
    let scanned = || vec![Proof::Scanned("/3ds/game.3dsx".into())];
    assert_eq!(seen(&fs, Vec::new(), file(), &releases), [(0, scanned(), true), (1, scanned(), true)]);
    let by_title = || vec![Proof::Title(PADDLE)];
    let named = |name| seen(&fs, families(vec![title(PADDLE, name, 1 << 10)]), file(), &releases);
    assert_eq!(named("Paddle"), [(0, by_title(), false), (1, scanned(), true)]);
    assert_eq!(named("Paddle: Two"), [(0, scanned(), true), (1, by_title(), false)]);
    for undecided in ["Lumen", ""] {
        assert_eq!(named(undecided), [(0, by_title(), false), (1, scanned(), true)], "{undecided}");
    }
}

#[test]
fn an_app_with_anothers_id_and_number_is_not_told_by_its_title() {
    // Relay-HR packs Paddle under Paddle's ID and number.
    let number = 2 << 10 | 13 << 4 | 7;
    let releases = [
        release("Paddle", "v2.13.7", &[0xF_A001, 0xF_A002], &[]),
        Release { packed: Some(number), ..release("Relay-HR", "v0.3.9.0", &[0xF_A001], &[]) },
    ];
    let fs = card("packed-alike", &[]);
    let stands = |name, version| {
        let listed =
            rows(families(vec![title(PADDLE, name, version)]), Vec::new(), &[], &[], &releases, Order::default());
        let found = all(&placed(&fs, &releases), &listed, &releases, &Shared::of(&releases));
        found.into_iter().map(|app| (app.release, app.standing, app.version.unwrap_or_default())).collect::<Vec<_>>()
    };
    for name in ["Paddle", "Pad Dle", "Paddle Selector", ""] {
        assert_eq!(stands(name, number), [(0, Standing::Current, "2.13.7".into())], "{name}");
        assert_eq!(stands(name, number - 1), [(0, Standing::Outdated, "2.13.6".into())], "{name}");
    }
    assert_eq!(stands("Relay-HR", number), [(1, Standing::Unknown, String::new())], "by its own name");
}

#[test]
fn a_path_two_rows_name_proves_neither_and_an_own_one_proves_its_app() {
    let shared = "/luma/plugins/default.3gx";
    let releases = [
        release("Plugin", "v1", &[], &[shared, shared]),
        release("Other", "v1", &[], &["/luma/plugins/Default.3gx", "/other.bin"]),
        release("Twice", "v1", &[], &["/twice.bin", "/twice.bin"]),
    ];
    let of = |name: &str, paths: &[&str]| {
        let files: Vec<(&str, u64)> = paths.iter().map(|path| (*path, LATE)).collect();
        seen(&card(name, &files), Vec::new(), Vec::new(), &releases)
    };
    let both = vec![Proof::Path(shared.into()); 2];
    let other = "/luma/plugins/Default.3gx";
    assert_eq!(of("shared-path", &[shared]), [(0, both.clone(), true), (1, path(other), true)]);
    let expected =
        [(0, both, true), (1, path("/other.bin"), false), (2, vec![Proof::Path("/twice.bin".into()); 2], false)];
    assert_eq!(of("own-path", &[shared, "/other.bin", "/twice.bin"]), expected);
}

#[test]
fn a_launcher_proves_the_one_app_it_names_of_those_naming_its_file() {
    let releases = [
        release("3ds-hbmenu", "v2.4.4", &[], &["/boot.3dsx"]),
        release("GridLauncher", "v140", &[], &["/BOOT.3dsx", "/grid.bin"]),
        release("The Pirate Launcher", "v2.4.3-c", &[], &["/boot.3dsx"]),
    ];
    let of = |name: &str, bytes: Vec<u8>| {
        let fs = card(name, &[("/boot.3dsx", LATE), ("/grid.bin", LATE)]);
        std::fs::write(root(name).join("boot.3dsx"), bytes).unwrap();
        let shared = Shared::of(&releases);
        let found = all(&placed(&fs, &releases), &[], &releases, &shared);
        found.into_iter().map(|app| (app.release, app.is_shared, app.standing, app.version)).collect::<Vec<_>>()
    };
    let grid = (1, false, Standing::Current, None);
    let told = |at, standing, version: &str| (at, false, standing, Some(version.to_string()));
    let menu = |publisher, title| program_by(publisher, title, 0);
    assert_eq!(of("menu", menu("team", "Homebrew Menu v2.4.3")), [told(0, Standing::Outdated, "v2.4.3"), grid.clone()]);
    assert_eq!(
        of("pirate", menu("Alexyo21", "Homebrew Menu v2.4.3")),
        [grid.clone(), told(2, Standing::Current, "v2.4.3")]
    );
    assert_eq!(of("grid", menu("", "GridLauncher v139")), [told(1, Standing::Outdated, "v139")]);
    let shared = |at| (at, true, Standing::Current, None);
    assert_eq!(of("unknown", menu("", "Lumen v1")), [shared(0), grid, shared(2)], "it proves none");
}

#[test]
fn a_launcher_of_no_listed_app_leaves_the_file_to_its_rows() {
    let releases = [release("Start", "v1", &[], &["/boot.3dsx"])];
    let fs = card("launcher-unlisted", &[("/boot.3dsx", LATE)]);
    std::fs::write(root("launcher-unlisted").join("boot.3dsx"), program_by("", "Homebrew Menu v2", 0)).unwrap();
    let found = all(&placed(&fs, &releases), &[], &releases, &Shared::of(&releases));
    assert_eq!(found.iter().map(|app| (app.release, app.is_shared)).collect::<Vec<_>>(), [(0, false)]);
}

#[test]
fn the_four_known_apps_are_found_their_own_way() {
    let files = [
        ("/boot.firm", EARLY),
        ("/luma/payloads/GodMode9.firm", EARLY),
        ("/luma/payloads/open_agb_firm.firm", LATE),
        ("/_nds/TWiLightMenu/main.srldr", EARLY),
    ];
    let fs = card("known", &files);
    let payload = |name: &str, version: &str, written| {
        let path = format!("/luma/payloads/{name}");
        Firm::File(FirmFile { path, version: version.into(), written: Some(written), ..FirmFile::default() })
    };
    let luma = Firm::Luma(Luma::decode(13 << 24 | 5 << 16, None));
    let firms = [luma, payload("GodMode9.firm", "v2.2.3", EARLY), payload("open_agb_firm.firm", "", LATE)];
    let nand = Title { media: Some(Media::Nand), ..title(known::TWILIGHT_TITLE, "TWiLight Menu++", 0) };
    let mut twilight = families(vec![nand]);
    twilight[0].file_version = Some(Version { major: 27, minor: 25, micro: 1 });
    let scanned = |name: &str| vec![Proof::Scanned(format!("/luma/payloads/{name}"))];
    let menu = vec![Proof::Title(known::TWILIGHT_TITLE), Proof::Path("/_nds/TWiLightMenu/main.srldr".into())];
    let expected = [
        ("Luma3DS", vec![Proof::Running, Proof::Path("/boot.firm".into())], Standing::Current, Some("13.5.0")),
        ("GodMode9", scanned("GodMode9.firm"), Standing::Current, Some("2.2.3")),
        ("open_agb_firm", scanned("open_agb_firm.firm"), Standing::Current, None),
        ("TWiLight Menu++", menu, Standing::Current, Some("27.25.1")),
    ];
    assert_found(&fs, twilight, Vec::new(), &firms, &expected);
}

/// How the releases stand with `titles`, Paddle's file and `fs`.
fn readiness(fs: &HostFs, titles: &[Title]) -> Vec<(String, Option<Readiness>)> {
    let releases = releases();
    let mut listed = families(titles.to_vec());
    Programs::read(fs).apply(&mut listed);
    let listed = rows(listed, vec![homebrew("/3ds/Paddle.3dsx", LATE)], &[], &[], &releases, Order::default());
    let found = all(&placed(fs, &releases), &listed, &releases, &Shared::of(&releases));
    found.into_iter().map(|app| (releases[app.release].name.clone(), app.readiness)).collect()
}

#[test]
fn a_ds_type_app_stands_as_its_title_and_its_files_are_there() {
    let program = "/_nds/TWiLightMenu/main.srldr";
    let fs = card("ds-type", &[(program, EARLY), ("/3ds/Paddle.3dsx", LATE)]);
    std::fs::write(root("ds-type").join(&program[1..]), vec![0; 20 << 10]).unwrap();
    let title = Title { media: Some(Media::Nand), ..title(known::TWILIGHT_TITLE, "TWiLight Menu++", 0) };
    let paddle = ("Paddle".to_string(), None);
    let menu = |state| ("TWiLight Menu++".to_string(), Some(state));
    let installed = std::slice::from_ref(&title);
    assert_eq!(readiness(&fs, installed), [paddle.clone(), menu(Readiness::Ready)]);
    assert_eq!(readiness(&fs, &[]), [paddle.clone(), menu(Readiness::NoTitle)], "its title was removed");
    std::fs::remove_file(root("ds-type").join(&program[1..])).unwrap();
    assert_eq!(readiness(&fs, installed), [paddle.clone(), menu(Readiness::NoFiles)], "its files were deleted");
    assert_eq!(readiness(&fs, &[]), [paddle], "nothing of it is left");
}

#[test]
fn an_added_store_has_so_many_looks_and_one_a_path() {
    let looks = Arc::new(AtomicUsize::new(0));
    let counted = looks.clone();
    let at: Moment = Box::new(move |op| {
        counted.fetch_add(usize::from(matches!(op, Op::Stat(_))), Ordering::Relaxed);
        None
    });
    let state = State::new(Settings::default());
    let fs = Snag { inner: card("looks", &[("/a", LATE)]), state: state.clone(), at };
    let job = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    let read = |releases: &[Release]| {
        looks.store(0, Ordering::Relaxed);
        let found = Placed::read_added(&fs, releases, &job.transfer).0;
        (looks.load(Ordering::Relaxed), found.iter().map(|placement| placement.release).collect::<Vec<_>>())
    };
    let named = |file: &str| release("App", "v1", &[], &[file]);
    let same: Vec<Release> = ["/a", "/A", "//a/", "/b", "/B"].map(named).into();
    assert_eq!(read(&same), (2, vec![0, 1, 2]));
    let mut many: Vec<Release> = (0..MOST_ADDED - 1).map(|at| named(&format!("/{at}.png"))).collect();
    many.extend([named("/a"), named("/a"), named("/c")]);
    assert_eq!(read(&many), (MOST_ADDED, vec![MOST_ADDED - 1]));
}

#[test]
fn a_cancelled_reading_stops_asking_the_card() {
    let fs = card("cancelled", &[("/relay.nds", LATE)]);
    let state = State::new(Settings::default());
    let job = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
    job.transfer.cancel();
    assert_eq!(Placed::read(&fs, &releases(), &Shared::default(), None, &job.transfer), Placed::default());
    assert_ne!(placed(&fs, &releases()), Placed::default());
}
