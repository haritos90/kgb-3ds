//! The console's storages, which paths reach NAND, the app's files.

mod clash;
pub mod container;
mod game_card;
pub mod joined;
mod kept;
pub mod protected;
mod romfs;
pub mod saves;
pub(crate) mod served;
mod shared;

use crate::failure::Failure;
use lang::Label;
use std::io;

use crate::paths;
use crate::state::Reach;

pub use self::clash::{Clashes, OnClash};
pub use self::game_card::{GameCard, GameCardSlot, ROMFS_FOLDER, SAVE_FOLDER};
pub(crate) use self::kept::is_kept;
pub use self::kept::{
    ASIDES_FILE, AUTORUN_FILE, CHECKED_FILE, DIRS_FILE, DONE_FILE, GAMES_FILE, GAMES_HASH_FILE,
    GAMES_HASH_SIGNATURE_FILE, GAMES_INDEX_FILE, HASH_FILE, HASH_SIGNATURE_FILE, ICONS_FILE, KEPT_FILES,
    LAST_LINKS_FILE, MUSIC_FILE, MUSIC_RESUME_FILE, NET_FILE, PANICS_FILE, PARTS_FILE, PLAY_LATER_FILE, PLAYLISTS_FILE,
    PLAYS_FILE, RELEASES_FILE, REMOVED_FILE, RESUME_FILE, SETTINGS_FILE, STORE_FILE, STORES_FILE, TITLES_FILE,
    VIEWS_FILE, holds_kept, holds_undo, is_settings, is_undo, secret_at, secret_within,
};
pub use self::romfs::RomFs;
#[cfg(test)]
pub(crate) use self::romfs::tests::{file as memory_file, image as romfs_image};
pub(crate) use self::shared::{SHARED_FOLDERS, in_folder, in_nand};

const CTR_NAND_ROOT: &str = "/:ctrnand";
const TWL_NAND_ROOT: &str = "/:twlnand";
const GAME_CARD_ROOT: &str = "/:gamecard";
/// Where every game's save data is reached.
const SAVES_ROOT: &str = "/:saves";
/// The storages reached under a root of their own.
const ROOTED: [Storage; 4] = [Storage::CtrNand, Storage::TwlNand, Storage::GameCard, Storage::Saves];

/// Where a file lives on the console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Storage {
    Sd,
    /// The system's own memory.
    CtrNand,
    /// The memory of DSiWare and DSi mode.
    TwlNand,
    /// The cartridge in the slot; never changed.
    GameCard,
    /// Installed games' save data; changed only by a restore.
    Saves,
}

impl Storage {
    pub const ALL: [Storage; 5] = [Storage::Sd, Storage::CtrNand, Storage::TwlNand, Storage::GameCard, Storage::Saves];

    /// Its root; NAND roots hold a colon card paths refuse.
    pub fn root(self) -> &'static str {
        match self {
            Storage::Sd => "/",
            Storage::CtrNand => CTR_NAND_ROOT,
            Storage::TwlNand => TWL_NAND_ROOT,
            Storage::GameCard => GAME_CARD_ROOT,
            Storage::Saves => SAVES_ROOT,
        }
    }

    pub fn is_nand(self) -> bool {
        matches!(self, Storage::CtrNand | Storage::TwlNand)
    }

    /// Why nothing on it may change; none where it may.
    pub fn refusal(self) -> Option<Failure> {
        match self {
            Storage::GameCard => Some(Failure::GameCardReadOnly),
            Storage::Saves => Some(Failure::SavesReadOnly),
            Storage::Sd | Storage::CtrNand | Storage::TwlNand => None,
        }
    }

    /// Whether nothing on it may change.
    pub fn is_read_only(self) -> bool {
        self.refusal().is_some()
    }

    /// Its name, which also starts its paths on screen.
    pub fn label(self) -> Label {
        match self {
            Storage::Sd => Label::StorageSd,
            Storage::CtrNand => Label::StorageCtrNand,
            Storage::TwlNand => Label::StorageTwlNand,
            Storage::GameCard => Label::StorageGameCard,
            Storage::Saves => Label::StorageSaves,
        }
    }

    /// The storage `path` is on; none when it is malformed.
    pub fn of(path: &str) -> Option<Storage> {
        locate(path).map(|found| found.storage)
    }
}

/// A path as its storage and the path inside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Located<'a> {
    pub storage: Storage,
    /// Absolute within the storage, such as `/rw/sys`.
    pub within: &'a str,
}

/// `path` below `root`, as a path of its own.
fn below<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    match path.strip_prefix(root)? {
        "" => Some("/"),
        rest => rest.starts_with('/').then_some(rest),
    }
}

/// Whether `path` is absolute, without colons or parent steps.
fn is_plain(path: &str) -> bool {
    path.starts_with('/') && !path.contains(':') && !path.split('/').any(|part| part == "..")
}

/// Where `path` leads; none for anything unusual.
pub fn locate(path: &str) -> Option<Located<'_>> {
    let found = ROOTED.into_iter().find_map(|storage| below(path, storage.root()).map(|within| (storage, within)));
    let (storage, within) = found.unwrap_or((Storage::Sd, path));
    is_plain(within).then_some(Located { storage, within })
}

/// `path` as a title's archive takes it; refused when unusual.
pub fn plain(path: &str) -> io::Result<&str> {
    if is_plain(path) { Ok(path) } else { Err(Failure::InvalidPath.io(io::ErrorKind::InvalidInput)) }
}

/// Whether `path` may lead to NAND; true whenever unsure.
pub fn is_on_nand(path: &str) -> bool {
    locate(path).is_none_or(|found| found.storage.is_nand())
}

/// `path` inside `storage`; refused when it leads elsewhere.
pub fn within(storage: Storage, path: &str) -> io::Result<&str> {
    match locate(path) {
        Some(found) if found.storage == storage => Ok(found.within),
        _ => Err(Failure::AccessDenied.io(io::ErrorKind::PermissionDenied)),
    }
}

/// How a delete runs beside other card work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Quick; nothing waits for it.
    Short,
    /// Long, a listed job; other card work waits.
    Background,
    /// Long, followed on the Files screen.
    Foreground,
}

/// A file action that writes or removes, by its paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Delete {
        paths: Vec<String>,
        pace: Pace,
    },
    /// `sources` copied into the folder `target`.
    Copy {
        sources: Vec<String>,
        target: String,
        on_clash: OnClash,
    },
    Move {
        sources: Vec<String>,
        target: String,
        on_clash: OnClash,
    },
    Rename {
        from: String,
        to: String,
    },
    NewFolder {
        path: String,
    },
    NewFile {
        path: String,
    },
    /// Unpacks beside the archive, which `how` may delete.
    Extract {
        archive: String,
        how: Unpack,
    },
    /// `deletes_source` deletes the packages once installed.
    Install {
        paths: Vec<String>,
        deletes_source: bool,
    },
    /// Edited text written over `path`, perhaps a changed file.
    SaveEdit {
        path: String,
        is_replacing: bool,
    },
}

impl Change {
    /// Whether it writes or removes on NAND; true when unsure.
    pub fn changes_nand(&self) -> bool {
        let any = |list: &[String]| list.iter().any(|path| is_on_nand(path));
        match self {
            Change::Delete { paths, .. } => any(paths),
            Change::Copy { sources, target, .. } => {
                is_on_nand(target) || sources.iter().any(|source| is_on_nand(&paths::join(target, paths::name(source))))
            }
            Change::Move { sources, target, .. } => is_on_nand(target) || any(sources),
            Change::Rename { from, to } => is_on_nand(from) || is_on_nand(to),
            Change::NewFolder { path } | Change::NewFile { path } | Change::SaveEdit { path, .. } => is_on_nand(path),
            Change::Extract { archive, .. } => is_on_nand(archive) || is_on_nand(&Unpack::target(archive)),
            Change::Install { paths, deletes_source: remove } => *remove && any(paths),
        }
    }

    /// Who may cancel the job it starts on the console.
    pub fn reach(&self) -> Reach {
        // A NAND change stopped halfway can harm the console.
        if self.changes_nand() { Reach::Console } else { Reach::Anywhere }
    }

    /// Whether it changes the undo space or copies from it.
    pub fn touches_undo(&self) -> bool {
        let reaches = |list: &[String]| list.iter().any(|path| holds_undo(path));
        match self {
            Change::Delete { paths, .. } => reaches(paths),
            Change::Copy { sources, target, .. } | Change::Move { sources, target, .. } => {
                places_in_undo(sources, target)
            }
            Change::Rename { from, to } => holds_undo(from) || is_undo(to),
            Change::NewFolder { path } | Change::NewFile { path } | Change::SaveEdit { path, .. } => is_undo(path),
            Change::Extract { archive, how } => is_undo(archive) || is_undo(&how.destination(archive)),
            Change::Install { paths, .. } => paths.iter().any(|path| is_undo(path)),
        }
    }

    /// Why it runs for nobody: it takes a secret elsewhere.
    pub fn takes_secret(&self) -> Option<Failure> {
        match self {
            Change::Copy { sources, .. } | Change::Move { sources, .. } => secret_among(sources),
            Change::Rename { from, .. } => secret_within(from),
            Change::Delete { .. }
            | Change::NewFolder { .. }
            | Change::NewFile { .. }
            | Change::Extract { .. }
            | Change::Install { .. }
            | Change::SaveEdit { .. } => None,
        }
    }

    /// Whether it makes, replaces or removes a kept file.
    pub fn changes_kept(&self) -> bool {
        let any = |list: &[String]| list.iter().any(|path| holds_kept(path));
        match self {
            Change::Copy { sources, target, .. } => places_kept(sources, target),
            Change::Move { sources, target, .. } => any(sources) || places_kept(sources, target),
            Change::Delete { paths, .. } | Change::Install { paths, deletes_source: true } => any(paths),
            Change::Rename { from, to } => holds_kept(from) || holds_kept(to),
            Change::NewFolder { path } | Change::NewFile { path } | Change::SaveEdit { path, .. } => holds_kept(path),
            // What it unpacks is told only as it unpacks.
            Change::Extract { archive, how } => how.is_into_folder && holds_kept(&Unpack::target(archive)),
            Change::Install { .. } => false,
        }
    }
}

/// Whether a source lands in `target` as a kept file.
pub fn places_kept(sources: &[String], target: &str) -> bool {
    sources.iter().any(|source| holds_kept(&paths::join(target, paths::name(source))))
}

/// Why one of `sources` is copied nowhere, if so.
pub fn secret_among(sources: &[String]) -> Option<Failure> {
    sources.iter().find_map(|source| secret_within(source))
}

/// Whether placing `sources` into `target` reaches the undo space.
pub fn places_in_undo(sources: &[String], target: &str) -> bool {
    let lands = |source: &String| holds_undo(source) || holds_undo(&paths::join(target, paths::name(source)));
    is_undo(target) || sources.iter().any(lands)
}

/// Where an archive unpacks, and whether it stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unpack {
    /// Into a new folder named after it, else beside it.
    pub is_into_folder: bool,
    /// Deleted once all of it was extracted.
    pub deletes_after: bool,
}

impl Default for Unpack {
    fn default() -> Unpack {
        Unpack { is_into_folder: true, deletes_after: false }
    }
}

impl Unpack {
    /// The folder `archive` is extracted into.
    pub fn target(archive: &str) -> String {
        paths::join(paths::parent(archive), paths::stem(paths::name(archive)))
    }

    /// Where `archive` unpacks: its own folder, or beside it.
    pub fn destination(self, archive: &str) -> String {
        if self.is_into_folder { Unpack::target(archive) } else { paths::parent(archive).to_string() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SD: &str = "/3ds/a.cia";
    const CTR: &str = "/:ctrnand/rw/sys/SecureInfo_A";
    const TWL: &str = "/:twlnand/sys/log";
    /// Paths whose storage is in doubt.
    const DOUBTFUL: [&str; 9] =
        ["", "3ds", "/a:b", "/:other/x", "/:ctrnandx/y", "/a/../:ctrnand", "/..", "sdmc:/x", "\\:ctrnand"];

    fn list(paths: &[&str]) -> Vec<String> {
        paths.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn locates_each_storage_and_refuses_the_unusual() {
        let at = |path| locate(path).map(|found| (found.storage, found.within));
        assert_eq!(at("/"), Some((Storage::Sd, "/")));
        assert_eq!(at(SD), Some((Storage::Sd, SD)));
        assert_eq!(at("/日本/ a b "), Some((Storage::Sd, "/日本/ a b ")));
        assert_eq!(at("/:ctrnand"), Some((Storage::CtrNand, "/")));
        assert_eq!(at(CTR), Some((Storage::CtrNand, "/rw/sys/SecureInfo_A")));
        assert_eq!(at("/:twlnand/"), Some((Storage::TwlNand, "/")));
        assert_eq!(at("/:ctrnand/a:b"), None);
        assert_eq!(at("/:gamecard"), Some((Storage::GameCard, "/")));
        assert_eq!(at("/:gamecard/RomFS/a.bin"), Some((Storage::GameCard, "/RomFS/a.bin")));
        assert_eq!(at("/:gamecardx/a"), None);
        assert!(!is_on_nand("/:gamecard/Save data") && Storage::GameCard.is_read_only());
        assert_eq!(at("/:saves"), Some((Storage::Saves, "/")));
        assert_eq!(at("/:saves/Dash Karts 7/main"), Some((Storage::Saves, "/Dash Karts 7/main")));
        assert_eq!(at("/:savesx/a"), None);
        assert!(!is_on_nand("/:saves/Dash Karts 7"));
        let read_only = [Storage::GameCard, Storage::Saves];
        assert!(Storage::ALL.iter().filter(|storage| storage.is_read_only()).eq(&read_only));
        assert_eq!(read_only.map(Storage::refusal), [Some(Failure::GameCardReadOnly), Some(Failure::SavesReadOnly)]);
        assert_eq!(plain("/a/b").unwrap(), "/a/b");
        for path in ["a", "/a:b", "/a/../b", ""] {
            assert_eq!(plain(path).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{path:?}");
        }
        for path in DOUBTFUL {
            assert_eq!(at(path), None, "{path:?}");
            assert!(is_on_nand(path), "{path:?}");
        }
        assert!(!is_on_nand(SD) && !is_on_nand("/") && is_on_nand(CTR) && is_on_nand(TWL));
        assert!(Storage::ALL.iter().all(|storage| Storage::of(storage.root()) == Some(*storage)));
    }

    #[test]
    fn a_storage_takes_only_its_own_paths() {
        assert_eq!(within(Storage::Sd, SD).unwrap(), SD);
        assert_eq!(within(Storage::CtrNand, CTR).unwrap(), "/rw/sys/SecureInfo_A");
        for (storage, path) in
            [(Storage::Sd, CTR), (Storage::CtrNand, SD), (Storage::CtrNand, TWL), (Storage::Sd, "/a:b")]
        {
            assert_eq!(within(storage, path).unwrap_err().kind(), io::ErrorKind::PermissionDenied, "{path}");
        }
    }

    #[test]
    fn deleting_renaming_and_making_on_nand_change_it() {
        assert!(!Change::Delete { paths: list(&[SD, "/b"]), pace: Pace::Short }.changes_nand());
        assert!(Change::Delete { paths: list(&[SD, CTR]), pace: Pace::Short }.changes_nand());
        assert!(Change::Delete { paths: list(&[TWL]), pace: Pace::Short }.changes_nand());
        assert!(!Change::Delete { paths: Vec::new(), pace: Pace::Short }.changes_nand());
        let rename = |from: &str, to: &str| Change::Rename { from: from.into(), to: to.into() }.changes_nand();
        assert!(!rename(SD, "/3ds/b.cia") && rename(CTR, "/:ctrnand/rw/sys/B") && rename(SD, CTR) && rename(CTR, SD));
        for path in [CTR, TWL, "/:ctrnand/new"] {
            assert!(Change::NewFolder { path: path.into() }.changes_nand());
            assert!(Change::NewFile { path: path.into() }.changes_nand());
        }
        assert!(!Change::NewFolder { path: "/new".into() }.changes_nand());
        assert!(!Change::NewFile { path: "/new.txt".into() }.changes_nand());
        for is_replacing in [false, true] {
            let save = |path: &str| Change::SaveEdit { path: path.into(), is_replacing }.changes_nand();
            assert!(save(CTR) && save(TWL) && save("/:ctrnand/new"));
            assert!(!save("/new.txt") && !save(SD));
        }
    }

    #[test]
    fn copies_change_nand_only_into_it_and_moves_either_way() {
        let on_clash = OnClash::Fail;
        let copy =
            |sources: &[&str], target: &str| Change::Copy { sources: list(sources), target: target.into(), on_clash };
        let shift =
            |sources: &[&str], target: &str| Change::Move { sources: list(sources), target: target.into(), on_clash };
        // Copying from NAND to the card only reads NAND.
        assert!(!copy(&[SD], "/backup").changes_nand());
        assert!(!copy(&[CTR, TWL], "/backup").changes_nand());
        assert!(copy(&[SD], "/:ctrnand/rw").changes_nand());
        assert!(copy(&[CTR], "/:twlnand").changes_nand());
        assert!(!shift(&[SD], "/backup").changes_nand());
        assert!(shift(&[CTR], "/backup").changes_nand());
        assert!(shift(&["/backup/a", TWL], "/backup").changes_nand());
        assert!(shift(&[SD], "/:ctrnand").changes_nand());
        assert!(shift(&[CTR], "/:ctrnand/rw").changes_nand());
        for doubt in DOUBTFUL {
            assert!(copy(&[SD], doubt).changes_nand() && shift(&[doubt], "/backup").changes_nand(), "{doubt:?}");
            assert!(Change::Delete { paths: list(&[doubt]), pace: Pace::Short }.changes_nand(), "{doubt:?}");
        }
    }

    #[test]
    fn extracting_and_installing_change_nand_where_they_write() {
        let extract = |archive: &str, deletes_after: bool| {
            let how = Unpack { is_into_folder: !deletes_after, deletes_after };
            Change::Extract { archive: archive.into(), how }.changes_nand()
        };
        assert!(!extract("/a.zip", false) && !extract("/a.zip", true));
        assert!(extract("/:ctrnand/a.zip", false) && extract("/:twlnand/a.7z", true));
        let install = |paths: &[&str], deletes_source: bool| {
            Change::Install { paths: list(paths), deletes_source }.changes_nand()
        };
        // Installing only reads the package unless it is deleted after.
        assert!(!install(&[SD], false) && !install(&[SD], true) && !install(&["/:ctrnand/a.cia"], false));
        assert!(install(&[SD, "/:ctrnand/a.cia"], true));
    }

    #[test]
    fn every_change_in_the_undo_space_or_out_of_it_is_known() {
        const KEPT: &str = "/3ds/kgb/undo/4/0";
        let on_clash = OnClash::Fail;
        let delete = |path: &str| Change::Delete { paths: list(&[path]), pace: Pace::Short };
        let copy = |from: &str, to: &str| Change::Copy { sources: list(&[from]), target: to.into(), on_clash };
        let shift = |from: &str, to: &str| Change::Move { sources: list(&[from]), target: to.into(), on_clash };
        let rename = |from: &str, to: &str| Change::Rename { from: from.into(), to: to.into() };
        let how = Unpack::default();
        let touching = [
            delete(KEPT),
            delete("/3ds/kgb"),
            copy(KEPT, "/backup"),
            copy("/3ds", "/backup"),
            copy(SD, "/3ds/kgb/undo/4"),
            shift(KEPT, "/backup"),
            shift(SD, "/3ds/kgb/undo"),
            rename(KEPT, "/3ds/kgb/undo/4/1"),
            rename("/3ds/kgb", "/3ds/other"),
            rename("/3ds/kgb/notes", "/3ds/kgb/undo"),
            copy("/backup/kgb", "/3ds"),
            copy("/backup/3ds", "/"),
            shift("/backup/undo", "/3ds/kgb"),
            Change::NewFolder { path: "/3ds/kgb/undo/new".into() },
            Change::NewFile { path: "/3ds/kgb/undo/new.txt".into() },
            Change::Extract { archive: "/3ds/kgb/undo/4/0.zip".into(), how },
            Change::Extract { archive: "/3ds/kgb/undo.zip".into(), how },
            Change::Install { paths: list(&["/3ds/kgb/undo/4/0.cia"]), deletes_source: false },
            Change::SaveEdit { path: "/3ds/kgb/undo/4/0.ini".into(), is_replacing: false },
        ];
        for change in &touching {
            assert!(change.touches_undo(), "{change:?}");
        }
        let apart = [
            delete(SD),
            copy(SD, "/3ds/kgb"),
            copy("/backup/kgb", "/backup/old"),
            shift("/3ds/kgb/notes", "/backup"),
            rename(SD, "/3ds/b.cia"),
            Change::NewFolder { path: "/3ds/kgb/new".into() },
            Change::Extract { archive: "/a.zip".into(), how },
            Change::Install { paths: list(&[SD]), deletes_source: true },
            Change::SaveEdit { path: "/3ds/kgb/notes.txt".into(), is_replacing: true },
        ];
        for change in &apart {
            assert!(!change.touches_undo(), "{change:?}");
        }
    }

    #[test]
    fn only_the_console_cancels_what_changes_nand() {
        let on_clash = OnClash::Replace;
        let copy = |target: &str| Change::Copy { sources: list(&[SD]), target: target.into(), on_clash }.reach();
        assert_eq!((copy("/backup"), copy("/:ctrnand/rw")), (Reach::Anywhere, Reach::Console));
        assert_eq!(Change::Delete { paths: list(&[TWL]), pace: Pace::Short }.reach(), Reach::Console);
        let save = |path: &str| Change::SaveEdit { path: path.into(), is_replacing: false }.reach();
        assert_eq!((save("/:ctrnand/rw/x.ini"), save("/3ds/x.ini")), (Reach::Console, Reach::Anywhere));
    }
}
