use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use super::*;
use crate::card::{Wrap, read_capped};
use crate::config::Settings;
use crate::failure::Failure;
use crate::files::{self, Job};
use crate::host::HostFs;
use crate::lock::LockExt;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};
use crate::state::State;
use crate::storage::joined::Storages;
use crate::storage::served::Served;
use crate::storage::{OnClash, Pace, SHARED_FOLDERS, Unpack};

mod anywhere;
mod dsi;
mod names;
mod saves;
mod writes;

const SECURE_INFO: &str = "/:ctrnand/rw/sys/SecureInfo_A";

fn list(paths: &[&str]) -> Vec<String> {
    paths.iter().map(ToString::to_string).collect()
}

fn delete(paths: &[&str]) -> Change {
    Change::Delete { paths: list(paths), pace: Pace::Short }
}

fn guard(change: &Change) -> Option<Protection> {
    protection(change).map(|found| found.protection)
}

#[test]
fn each_listed_file_takes_its_level_in_any_case() {
    let unique = [
        "rw/sys/SecureInfo_B",
        "rw/sys/SecureInfo_C",
        "rw/sys/LocalFriendCodeSeed_A",
        "private/movable.sed",
        "ro/sys/HWCAL1.dat",
    ];
    for path in unique {
        assert_eq!(guard(&delete(&[&format!("/:ctrnand/{path}")])), Some(Protection::ConsoleUnique), "{path}");
    }
    for name in ["ticket.db", "certs.db", "title.db", "import.db", "tmp_t.db", "tmp_i.db"] {
        assert_eq!(guard(&delete(&[&format!("/:ctrnand/dbs/{name}")])), Some(Protection::TitleDatabase), "{name}");
    }
    assert_eq!(guard(&delete(&["/:ctrnand/RW/SYS/secureinfo_a"])), Some(Protection::ConsoleUnique));
    assert_eq!(guard(&delete(&["/:ctrnand//rw/sys/SecureInfo_A/"])), Some(Protection::ConsoleUnique));
    for path in ["/:twlnand/sys/TWLFontTable.dat", "/:twlnand/shared1/other.dat", "/:twlnand/shared2/a"] {
        assert_eq!(guard(&delete(&[path])), Some(Protection::TwlSystem), "{path}");
    }
    assert_eq!(
        (Protection::TwlSystem.keys(), Protection::TitleDatabase.keys(), Protection::ConsoleUnique.keys()),
        (5, 6, 6)
    );
}

#[test]
fn other_nand_files_and_the_card_have_no_guard() {
    let free = [
        "/:ctrnand/rw/sys/rand_seed",
        "/:ctrnand/data/a/extdata/b",
        "/:ctrnand/dbs/other.db",
        "/:twlnand/title/x",
        "/3ds/a",
    ];
    for path in free {
        assert_eq!(guard(&delete(&[path])), None, "{path}");
    }
    // The same names off NAND are not the console's.
    assert_eq!(guard(&delete(&["/rw/sys/SecureInfo_A", "/:gamecard/movable.sed", "/:ctrnand/sys"])), None);
    assert_eq!(guard(&Change::NewFolder { path: "/:ctrnand/dbs/new".into() }), None);
}

#[test]
fn folders_holding_a_guarded_file_take_its_level() {
    for folder in ["/:ctrnand/rw/sys", "/:ctrnand/rw", "/:ctrnand/private", "/:ctrnand/ro/sys", "/:ctrnand"] {
        assert_eq!(guard(&delete(&[folder])), Some(Protection::ConsoleUnique), "{folder}");
    }
    assert_eq!(guard(&delete(&["/:ctrnand/dbs"])), Some(Protection::TitleDatabase));
    assert_eq!(guard(&delete(&["/:twlnand", "/:twlnand/sys/log"])), Some(Protection::ConsoleUnique));
    assert_eq!(guard(&Change::NewFile { path: "/:twlnand/sys/new".into() }), Some(Protection::TwlSystem));
}

#[test]
fn saving_an_edit_takes_the_level_of_the_file_it_writes() {
    let save = |path: &str| Change::SaveEdit { path: path.into(), is_replacing: false };
    assert_eq!(guard(&save("/:ctrnand/rw/sys/SecureInfo_A")), Some(Protection::ConsoleUnique));
    assert_eq!(guard(&save("/:twlnand/sys/new")), Some(Protection::TwlSystem));
    assert_eq!(guard(&save("/:ctrnand/title/a")), None);
    assert_eq!(guard(&save("/3ds/a.ini")), None);
    assert!(changes_title_data(&save("/Nintendo 3DS/ID0/ID1/title/a.ini")));
    assert!(!changes_title_data(&save("/3ds/a.ini")));
}

#[test]
fn the_strongest_reached_path_is_named() {
    let mixed = delete(&["/:ctrnand/data/a", "/:ctrnand/dbs/title.db", SECURE_INFO, "/:twlnand/sys/a"]);
    assert_eq!(protection(&mixed), Some(Protected { path: SECURE_INFO.into(), protection: Protection::ConsoleUnique }));
    assert_eq!(guard(&delete(&["/a:b"])), Some(Protection::ConsoleUnique));
}

/// Entries the network never reads.
fn unsent_entries() -> impl Iterator<Item = &'static Guarded> {
    GUARDED.iter().filter(|guarded| guarded.unsent != Unsent::Nothing)
}

#[test]
fn the_console_unique_entries_and_the_tickets_are_never_sent() {
    let mut unsent: Vec<&str> = unsent_entries().map(|guarded| guarded.path).collect();
    let unique = GUARDED.iter().filter(|guarded| guarded.protection == Protection::ConsoleUnique);
    let mut decided: Vec<&str> = unique.map(|guarded| guarded.path).chain(["dbs/ticket.db", "dbs/tmp_t.db"]).collect();
    unsent.sort_unstable();
    decided.sort_unstable();
    assert_eq!(unsent, decided);
    assert!(unsent_entries().all(|guarded| (guarded.unsent == Unsent::Inside) == (guarded.reach == Reach::Inside)));
}

#[test]
fn identifying_files_are_found_in_every_spelling_the_card_may_take() {
    let spellings = [
        "/:ctrnand/rw/sys/SecureInfo_A",
        "/:ctrnand/RW/SYS/SECUREINFO_B",
        "/:ctrnand/rw/sys/secureinfo_c",
        "/:ctrnand/rw/sys/localfriendcodeseed_a",
        "/:ctrnand//rw//sys/LocalFriendCodeSeed_B/",
        "/:ctrnand/./private/./movable.sed",
        "/:ctrnand/ro/sys/HWCAL0.dat.",
        "/:ctrnand/ro/sys/hwcal1.DAT ",
        "/:ctrnand/dbs/tıcket.db",
        "/:ctrnand/rw/sys/ſecureInfo_A",
        "/:ctrnand/rw\\sys\\SecureInfo_A",
        "/:ctrnand/rw/sys/SECURE~1",
        "/:ctrnand/private/MOVABL~1.SED",
        "/:ctrnand/dbs/tmp_t.db",
        "/:ctrnand/DBS/TMP_T.DB",
        "/:twlnand/sys/log/inspect.log",
        "/:twlnand/SYS/LOG/PRODUCT.LOG",
    ];
    // Their names count anywhere in either NAND part.
    let elsewhere = [
        "/:twlnand/rw/sys/SecureInfo_A",
        "/:twlnand/ticket.db",
        "/:twlnand/shared1/MOVABL~1.SED",
        "/:ctrnand/data/rw/sys/SecureInfo_A",
        "/:ctrnand/rw/sys-before/SecureInfo_B",
        "/:ctrnand/SecureInfo_C",
        "/:ctrnand/data/a/b/c/ticket.db",
        "/:ctrnand/private (2)/movable.sed",
        "/:ctrnand/title/HWCAL1.DAT",
        "/:twlnand/sys/log (2)/inspect.log",
        "/:ctrnand/data/x/product.log",
    ];
    for path in spellings.iter().chain(&elsewhere) {
        assert!(is_identifying(path) && holds_identifying(path), "{path}");
    }
    let others = [
        "/:ctrnand/rw/sys/rand_seed",
        "/:ctrnand/rw/sys/SecureInfo_D",
        "/:ctrnand/rw/sys/SecureInfo",
        "/:ctrnand/rw/sys/SecureInfo_A/inside",
        "/:ctrnand/dbs/title.db",
        "/:ctrnand/dbs/certs.db",
        "/:ctrnand/dbs/tmp_i.db",
        "/:ctrnand/dbs/import.db",
        "/:ctrnand/title/ticket.db.bak",
        "/:ctrnand/rw/sys/../sys/SecureInfo_A",
        "/:ctrnand/title/notes~final-version.txt",
        "/:ctrnand/rw/sys/SECURE~1234",
        "/:gamecard/private/movable.sed",
        "/private/movable.sed",
    ];
    for path in others {
        assert!(!is_identifying(path) && !holds_identifying(path), "{path}");
    }
    for folder in [
        "/:ctrnand",
        "/:ctrnand/rw",
        "/:ctrnand/RW/Sys",
        "/:ctrnand/private",
        "/:ctrnand/ro",
        "/:ctrnand/dbs/",
        "/:twlnand",
        "/:ctrnand/data",
    ] {
        assert!(holds_identifying(folder) && !is_identifying(folder), "{folder}");
    }
    for folder in ["/:ctrnand/title", "/:ctrnand/ro/other", "/:twlnand/title", "/", "/rw/sys"] {
        assert!(!holds_identifying(folder), "{folder}");
    }
}

/// Entries no other entry lies inside, made files below.
fn leaves() -> impl Iterator<Item = &'static Guarded> {
    let holds = |outer: &Guarded, inner: &Guarded| {
        outer.storage == inner.storage && outer.path != inner.path && leads(outer.path, inner.path)
    };
    GUARDED.iter().filter(move |guarded| !GUARDED.iter().any(|other| holds(guarded, other)))
}

/// A file at `guarded`'s place, or inside it for `Unsent::Inside`.
fn sample(guarded: &Guarded) -> String {
    let path = guarded.path.replace(ANY, "0123456789abcdef0123456789abcdef");
    if guarded.unsent == Unsent::Inside { format!("{path}/00010017/00000000") } else { path }
}

#[test]
fn every_marked_entry_is_refused_over_the_network_and_read_on_the_console() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/protected-unit");
    let _ = std::fs::remove_dir_all(&root);
    let place = |storage: Storage| root.join(format!("{storage:?}"));
    for guarded in leaves() {
        let file = place(guarded.storage).join(sample(guarded));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, guarded.path).unwrap();
    }
    let host = |storage: Storage| -> Arc<dyn Fs> { Arc::new(HostFs::new(place(storage)).unwrap().on(storage)) };
    let console =
        Storages::new(host(Storage::Sd)).with_nand(Some(host(Storage::CtrNand)), Some(host(Storage::TwlNand)));
    let network = Arc::new(console.clone().refusing_identifying());
    let settings = Settings { is_debug: true, is_nand_on: true, ..Settings::default() };
    let served = Served::new(network.clone(), State::new(settings));
    let refusal = |opened: io::Result<Box<dyn FileRead>>| opened.err().and_then(|error| Failure::carried(&error));
    for guarded in leaves() {
        let rooted = paths::join(guarded.storage.root(), &sample(guarded));
        let folder = SHARED_FOLDERS.iter().find(|folder| folder.storage == guarded.storage).unwrap();
        let shared = paths::join(folder.path, &sample(guarded));
        assert_eq!(read_capped(&console, &rooted, 64).unwrap(), guarded.path.as_bytes(), "{rooted}");
        assert_eq!(served.stat(&shared).unwrap().size, guarded.path.len() as u64, "{shared}");
        if guarded.unsent == Unsent::Nothing {
            assert_eq!(read_capped(&served, &shared, 64).unwrap(), guarded.path.as_bytes(), "{shared}");
        } else {
            assert_eq!(refusal(network.open(&rooted)), Some(Failure::UniqueToConsole), "{rooted}");
            assert_eq!(refusal(served.open(&shared)), Some(Failure::UniqueToConsole), "{shared}");
        }
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn title_data_is_the_card_folder_and_what_it_holds() {
    let inside = ["/Nintendo 3DS", "/nintendo 3ds/abc/title", "/Nintendo 3DS/"];
    for path in inside {
        assert!(changes_title_data(&delete(&[path])), "{path}");
    }
    for path in ["/Nintendo 3DSx", "/3ds/Nintendo 3DS", "/:ctrnand/Nintendo 3DS", "/"] {
        assert!(!changes_title_data(&delete(&[path])), "{path}");
    }
    let on_clash = OnClash::Fail;
    let copy =
        |sources: &[&str], target: &str| Change::Copy { sources: list(sources), target: target.into(), on_clash };
    assert!(changes_title_data(&copy(&["/backup/Nintendo 3DS"], "/")));
    assert!(!changes_title_data(&copy(&["/Nintendo 3DS/a"], "/backup")));
    let shift = Change::Move { sources: list(&["/Nintendo 3DS/a"]), target: "/backup".into(), on_clash };
    assert!(changes_title_data(&shift));
}

#[test]
fn every_mark_and_number_a_helper_adds_is_seen_through() {
    for wrap in Wrap::ALL {
        // A new mark fails to build here until listed.
        let at = match wrap {
            Wrap::Aside => 0,
            Wrap::Spare => 1,
            Wrap::Part => 2,
            Wrap::Respell => 3,
            Wrap::Upload => 4,
            Wrap::OldPart => 5,
            Wrap::OldUpload => 6,
        };
        assert_eq!(Wrap::ALL[at], wrap);
    }
    let marked = |path: &str| -> Vec<String> {
        let numbered =
            [false, true].map(|is_folder| paths::join("/d", &paths::numbered(paths::name(path), is_folder, 2)));
        Wrap::ALL.into_iter().flat_map(|wrap| wrap.forms(path)).chain(numbered).collect()
    };
    for wanted in ["SecureInfo_A", "movable.sed", "sys"] {
        let once = marked(&format!("/d/{wanted}"));
        let twice: Vec<String> = once.iter().flat_map(|path| marked(path)).collect();
        for path in once.iter().chain(&twice) {
            let name = paths::name(path);
            assert!(stands_for(name, wanted) && stands_for(&name.to_uppercase(), wanted), "{path}");
        }
    }
    // Cut for its number, a long name keeps its start.
    for path in marked(&format!("/d/SecureInfo_A{}", " (2)".repeat(60))) {
        assert!(stands_for(paths::name(&path), "SecureInfo_A"), "{path}");
    }
    for name in
        ["SecureInfo_A.bak", "SecureInfo_AB.part", ".SecureInfo_A.kgb-older", "SecureInfo_A (x)", "xSecureInfo_A"]
    {
        assert!(!stands_for(name, "SecureInfo_A"), "{name}");
    }
    let near = [format!(".~{}.kgb-old", "0".repeat(31)), format!("~{}.part", "g".repeat(32)), "0".repeat(32)];
    assert!(near.iter().all(|name| !stands_for(name, "SecureInfo_A")), "{near:?}");
}

#[test]
fn what_a_replace_sets_aside_is_refused_like_the_file() {
    let left = [
        "/:ctrnand/rw/sys/.SecureInfo_A.kgb-old",
        "/:ctrnand/RW/SYS/.SECUREINFO_B.KGB-OLD",
        "/:ctrnand/rw/.sys.kgb-old/SecureInfo_C",
        "/:ctrnand/rw/.sys.kgb-copy/LocalFriendCodeSeed_A",
        "/:ctrnand/rw/sys/LocalFriendCodeSeed_B.part",
        "/:ctrnand/private/.movable.sed.part",
        "/:ctrnand/private/movable (2).sed",
        "/:ctrnand/ro/sys (2)/HWCAL0.dat",
        "/:ctrnand/ro/sys/HWCAL1.dat.kgb-rename",
        "/:ctrnand/dbs/.ticket (3).db.kgb-old",
    ];
    // Left by too long names: these may stand for any.
    let bounded = |wrap: Wrap, path: &str| wrap.forms(path)[1].clone();
    let long = [
        bounded(Wrap::Aside, "/:ctrnand/rw/sys/SecureInfo_A"),
        paths::join("/:ctrnand/private", &paths::name(&bounded(Wrap::Upload, "/x/movable.sed")).to_uppercase()),
        bounded(Wrap::Respell, "/:ctrnand/ro/sys/HWCAL1.dat"),
        paths::join(&bounded(Wrap::Spare, "/:ctrnand/rw/sys"), "LocalFriendCodeSeed_A"),
        format!("{} (2)", bounded(Wrap::Part, "/:ctrnand/dbs/ticket.db")),
    ];
    for path in left.iter().copied().chain(long.iter().map(String::as_str)) {
        assert!(is_identifying(path) && holds_identifying(path), "{path}");
    }
    assert!(holds_identifying("/:ctrnand/rw/.sys.kgb-old") && !is_identifying("/:ctrnand/rw/.sys.kgb-old"));
    assert!(!is_identifying("/:ctrnand/rw/sys/.notes.dat.kgb-old"));
}

/// A NAND part that notes each name made on it.
struct Noting {
    inner: HostFs,
    made: Mutex<Vec<String>>,
}

impl Noting {
    fn note(&self, path: &str) {
        self.made.locked().push(path.to_string());
    }
}

impl Fs for Noting {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.note(path);
        self.inner.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.note(path);
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.note(path);
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.note(to);
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

#[test]
fn every_name_the_helpers_make_from_a_file_is_taken_for_it() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/protected-helpers");
    let _ = std::fs::remove_dir_all(&root);
    for folder in ["sd/restore/sys", "ctr/rw/sys"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    for file in ["sd/restore/SecureInfo_A", "sd/restore/sys/SecureInfo_A", "ctr/rw/sys/SecureInfo_A"] {
        std::fs::write(root.join(file), b"made up").unwrap();
    }
    let nand =
        Arc::new(Noting { inner: HostFs::new(root.join("ctr")).unwrap().on(Storage::CtrNand), made: Mutex::default() });
    let sd: Arc<dyn Fs> = Arc::new(HostFs::new(root.join("sd")).unwrap());
    let console = Storages::new(sd).with_nand(Some(nand.clone()), None).with_nand_writes();
    let file = "/:ctrnand/rw/sys/SecureInfo_A";
    card::write_whole(&console, file, b"one").unwrap();
    card::respell(&console, file, "/:ctrnand/rw/sys/SECUREINFO_A", |_| {}).unwrap();
    // Too long for marks, its spares carry a digest.
    let long = format!("{file}{}", " (2)".repeat(60));
    for bytes in [b"one", b"two"] {
        card::write_whole(&console, &long, bytes).unwrap();
    }
    let state = State::new(Settings::default());
    for on_clash in [OnClash::Replace, OnClash::Rename] {
        for (source, target) in [("/restore/SecureInfo_A", "/:ctrnand/rw/sys"), ("/restore/sys", "/:ctrnand/rw")] {
            let sources = [source.to_string()];
            let active = files::begin(&state, Job::Copy, &sources, crate::state::Reach::Anywhere);
            files::run_as(active, &console, &state, Job::Copy, &sources, target, on_clash);
        }
    }
    let mut made = nand.made.locked().clone();
    made.push(crate::upload::part_path(file));
    for mark in ["kgb-old", "kgb-copy", "kgb-part", "kgb-rename", " (", "/.", "/.~", "/~"] {
        assert!(made.iter().any(|path| path.contains(mark)), "no {mark:?} in {made:?}");
    }
    for path in &made {
        let name = paths::name(path);
        assert!(stands_for(name, "SecureInfo_A") || stands_for(name, "sys"), "{path}");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_change_guard_matches_every_spelling_the_read_guard_does() {
    let aside = Wrap::Aside.forms("/:ctrnand/rw/sys/SecureInfo_B")[1].clone();
    let spellings = [
        ("/:ctrnand/rw/sys/SECURE~1", "/:ctrnand/rw/sys/SecureInfo_A"),
        ("/:ctrnand/rw/sys/LOCALF~1", "/:ctrnand/rw/sys/LocalFriendCodeSeed_A"),
        ("/:ctrnand/RW~1/sys/SecureInfo_A", "/:ctrnand/rw/sys/SecureInfo_A"),
        ("/:ctrnand/rw/sys/\u{17f}ecureInfo_A", "/:ctrnand/rw/sys/SecureInfo_A"),
        ("/:ctrnand/dbs/tic\u{212a}et.db", "/:ctrnand/dbs/ticket.db"),
        ("/:ctrnand/dbs/t\u{131}cket.db", "/:ctrnand/dbs/ticket.db"),
        ("/:ctrnand/rw/sys/SecureInfo_A.", "/:ctrnand/rw/sys/SecureInfo_A"),
        ("/:ctrnand/private/movable.sed ", "/:ctrnand/private/movable.sed"),
        ("/:ctrnand/rw\\sys\\SecureInfo_C", "/:ctrnand/rw/sys/SecureInfo_C"),
        ("/:ctrnand/rw/sys/.SecureInfo_B.kgb-old", "/:ctrnand/rw/sys/SecureInfo_B"),
        ("/:ctrnand/ro/sys/HWCAL0 (2).dat", "/:ctrnand/ro/sys/HWCAL0.dat"),
        ("/:ctrnand/RO/SYS/hwcal1.DAT", "/:ctrnand/ro/sys/HWCAL1.dat"),
        (aside.as_str(), "/:ctrnand/rw/sys/SecureInfo_B"),
    ];
    let changes = |path: &str| {
        let renamed = Change::Rename { from: path.into(), to: "/:ctrnand/data/other".into() };
        [delete(&[path]), Change::NewFile { path: path.into() }, renamed]
    };
    for (odd, plain) in spellings {
        assert!(is_identifying(odd) && holds_identifying(odd), "read guard: {odd}");
        for (odd_change, plain_change) in changes(odd).iter().zip(&changes(plain)) {
            assert_eq!(guard(odd_change), guard(plain_change), "{odd_change:?}");
        }
    }
    let copy = |name: &str| Change::Copy {
        sources: vec![format!("/{name}")],
        target: "/:ctrnand/rw/sys".into(),
        on_clash: OnClash::Replace,
    };
    assert_eq!(guard(&copy("SECURE~1")), Some(Protection::ConsoleUnique));
    assert_eq!(guard(&delete(&["/:ctrnand/dbs/TICKET.DB"])), Some(Protection::TitleDatabase));
    // Inside a guarded folder, in any spelling too.
    for path in
        ["/:twlnand/SYS/twlfonttable.dat", "/:twlnand/\u{17f}ys/a", "/:twlnand/shared1./a", "/:twlnand/SHARED~1/a"]
    {
        assert_eq!(guard(&delete(&[path])), Some(Protection::TwlSystem), "{path}");
    }
    assert_eq!(guard(&delete(&["/:twlnand/sys\\photo"])), Some(Protection::TwlSystem));
    assert_eq!(guard(&delete(&["/:twlnand/SYS\\log\\Inspect.log"])), Some(Protection::ConsoleUnique));
}

#[test]
fn look_alike_spellings_are_refused_too() {
    let alike = [
        "Secure\u{130}nfo_A",
        "\u{ff33}ecure\u{ff29}nfo_\u{ff21}",
        "Se\u{301}cureInfo_A",
        "Se\u{200c}cureInfo_A",
        "Se\u{200d}cureInfo_A",
        "\u{feff}SecureInfo_A",
        "SecureInfo_A\u{3000}",
        "SecureInfo_A\u{a0}",
        "SECURE\u{ff5e}\u{ff11}",
        ".SecureInfo_A\u{ff0e}kgb-old",
    ];
    for name in alike {
        let path = format!("/:ctrnand/rw/sys/{name}");
        assert!(is_identifying(&path) && holds_identifying(&path), "{path}");
        assert_eq!(guard(&delete(&[&path])), Some(Protection::ConsoleUnique), "{path}");
    }
    for name in ["SecureInfo_\u{c4}", "S\u{e9}cureInfo_A", "SecureInfo_A\u{3000}x"] {
        assert!(!is_identifying(&format!("/:ctrnand/rw/sys/{name}")), "{name}");
    }
}
