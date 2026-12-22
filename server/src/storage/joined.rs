//! Every storage as one file system, NAND kept read-only.

use std::io;
use std::sync::Arc;

use super::protected::{holds_identifying, is_identifying};
use super::{GameCardSlot, Storage, locate, secret_at, secret_within};
use crate::failure::Failure;
use crate::files;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};

fn refused(why: Failure) -> io::Error {
    why.io(io::ErrorKind::PermissionDenied)
}

/// Routes each path to the storage it names.
#[derive(Clone)]
pub struct Storages {
    sd: Arc<dyn Fs>,
    /// None while NAND access is off.
    ctr_nand: Option<Arc<dyn Fs>>,
    twl_nand: Option<Arc<dyn Fs>>,
    /// The game card's files while one is inserted.
    game_card: GameCardSlot,
    /// Installed games' save data, never written here.
    saves: Option<Arc<dyn Fs>>,
    /// Only a confirmed change may write NAND.
    writes_nand: bool,
    /// Off for the network: what identifies this console stays.
    reads_identifying: bool,
    /// Off for a page's keys: files with a secret stay.
    writes_secrets: bool,
    /// The storage whose room `space` reports.
    room: Storage,
}

impl Storages {
    /// The SD card alone: every NAND path is refused.
    pub fn new(sd: Arc<dyn Fs>) -> Storages {
        Storages {
            sd,
            ctr_nand: None,
            twl_nand: None,
            game_card: GameCardSlot::default(),
            saves: None,
            writes_nand: false,
            reads_identifying: true,
            writes_secrets: true,
            room: Storage::Sd,
        }
    }

    /// Adds NAND, read-only; each member keeps to its storage.
    pub fn with_nand(self, ctr_nand: Option<Arc<dyn Fs>>, twl_nand: Option<Arc<dyn Fs>>) -> Storages {
        Storages { ctr_nand, twl_nand, ..self }
    }

    /// Reads the game card from `slot` while one is inserted.
    pub fn with_game_card(self, slot: GameCardSlot) -> Storages {
        Storages { game_card: slot, ..self }
    }

    /// Reads games' save data under its root.
    pub fn with_saves(self, saves: Arc<dyn Fs>) -> Storages {
        Storages { saves: Some(saves), ..self }
    }

    /// A copy that writes NAND, for a confirmed change only.
    pub fn with_nand_writes(&self) -> Storages {
        Storages { writes_nand: true, ..self.clone() }
    }

    /// The network's copy: what identifies this console stays unread.
    pub fn refusing_identifying(self) -> Storages {
        Storages { reads_identifying: false, ..self }
    }

    /// A copy for pages' keys: files with secrets stay.
    pub fn sparing_secrets(&self) -> Storages {
        Storages { writes_secrets: false, ..self.clone() }
    }

    /// A copy whose `space` is the room of `storage`.
    pub fn toward(&self, storage: Storage) -> Storages {
        Storages { room: storage, ..self.clone() }
    }

    pub fn has(&self, storage: Storage) -> bool {
        self.member(storage).is_ok()
    }

    pub fn has_nand(&self) -> bool {
        self.ctr_nand.is_some() || self.twl_nand.is_some()
    }

    /// Whether `path` names a storage that is open.
    pub fn reaches(&self, path: &str) -> bool {
        locate(path).is_some_and(|found| self.has(found.storage))
    }

    pub fn space_of(&self, storage: Storage) -> io::Result<Space> {
        self.member(storage)?.space()
    }

    pub fn cluster_of(&self, storage: Storage) -> Option<u64> {
        self.member(storage).ok()?.cluster()
    }

    fn member(&self, storage: Storage) -> io::Result<Arc<dyn Fs>> {
        let nand = |member: &Option<Arc<dyn Fs>>| member.clone().ok_or_else(|| refused(Failure::NandOff));
        match storage {
            Storage::Sd => Ok(self.sd.clone()),
            Storage::CtrNand => nand(&self.ctr_nand),
            Storage::TwlNand => nand(&self.twl_nand),
            Storage::GameCard => {
                self.game_card.current().ok_or_else(|| Failure::GameCardMissing.io(io::ErrorKind::NotFound))
            }
            Storage::Saves => self.saves.clone().ok_or_else(|| Failure::NotFound.io(io::ErrorKind::NotFound)),
        }
    }

    fn storage_of(path: &str) -> io::Result<Storage> {
        let found = locate(path).ok_or_else(|| Failure::InvalidPath.io(io::ErrorKind::InvalidInput))?;
        Ok(found.storage)
    }

    /// Where `path` is read.
    fn reader(&self, path: &str) -> io::Result<Arc<dyn Fs>> {
        self.member(Storages::storage_of(path)?)
    }

    /// Where `path` is written; NAND only when granted.
    fn writer(&self, path: &str) -> io::Result<Arc<dyn Fs>> {
        let storage = Storages::storage_of(path)?;
        if let Some(why) = storage.refusal() {
            return Err(refused(why));
        }
        if storage.is_nand() && !self.writes_nand {
            return Err(refused(Failure::NandUnconfirmed));
        }
        self.spare_secret(path, secret_at)?;
        self.member(storage)
    }

    /// Refuses changing `path` when `secret` names it, for pages.
    fn spare_secret(&self, path: &str, secret: fn(&str) -> Option<Failure>) -> io::Result<()> {
        let is_spared = !self.writes_secrets && secret(path).is_some();
        if is_spared { Err(refused(Failure::KeptReadOnly)) } else { Ok(()) }
    }

    /// Refuses `path` when it `reaches` what stays unread here.
    fn refuse_identifying(&self, path: &str, reaches: fn(&str) -> bool) -> io::Result<()> {
        if !self.reads_identifying && reaches(path) { Err(refused(Failure::UniqueToConsole)) } else { Ok(()) }
    }
}

impl Fs for Storages {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.reader(path)?.stat(path)
    }

    fn mtime(&self, path: &str) -> Option<u64> {
        self.reader(path).ok()?.mtime(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.reader(path)?.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        let member = self.reader(path)?;
        self.refuse_identifying(path, is_identifying)?;
        member.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.writer(path)?.create(path, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.writer(path)?.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.writer(path)?.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.writer(path)?.remove_file(path)
    }

    fn shrink(&self, path: &str, size: u64) -> io::Result<()> {
        self.writer(path)?.shrink(path, size)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.writer(path)?.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let member = self.writer(from)?;
        self.writer(to)?;
        [from, to].into_iter().try_for_each(|path| self.spare_secret(path, secret_within))?;
        // Under a new name, such a file would be read.
        self.refuse_identifying(from, holds_identifying)?;
        if Storages::storage_of(from)? == Storages::storage_of(to)? {
            return member.rename(from, to);
        }
        // Each storage is its own archive.
        files::move_across(self, from, to, None)
    }

    fn space(&self) -> io::Result<Space> {
        self.space_of(self.room)
    }

    fn cluster(&self) -> Option<u64> {
        self.cluster_of(self.room)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::host::HostFs;

    /// A card and both NAND parts on the host.
    struct Console {
        root: PathBuf,
        storages: Storages,
    }

    fn console(name: &str) -> Console {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/storage-unit").join(name);
        let _ = std::fs::remove_dir_all(&root);
        for (part, file) in [("sd", "card.txt"), ("ctr/rw/sys", "SecureInfo_A"), ("twl/sys", "log.txt")] {
            std::fs::create_dir_all(root.join(part)).unwrap();
            std::fs::write(root.join(part).join(file), part.as_bytes()).unwrap();
        }
        let host = |part: &str, storage: Storage| -> Arc<dyn Fs> {
            Arc::new(HostFs::new(root.join(part)).unwrap().on(storage).with_space(Space { free: 7, total: 9 }))
        };
        let storages = Storages::new(host("sd", Storage::Sd))
            .with_nand(Some(host("ctr", Storage::CtrNand)), Some(host("twl", Storage::TwlNand)));
        Console { root, storages }
    }

    fn kind<T>(result: io::Result<T>) -> io::ErrorKind {
        result.err().map_or(io::ErrorKind::Other, |error| error.kind())
    }

    #[test]
    fn reads_every_storage_and_writes_nand_only_when_granted() {
        let Console { root, storages } = console("grant");
        assert_eq!(storages.stat("/:ctrnand/rw/sys/SecureInfo_A").unwrap().size, 10);
        assert!(storages.stat("/:twlnand/sys").unwrap().is_folder && storages.stat("/card.txt").is_ok());
        let denied = io::ErrorKind::PermissionDenied;
        assert_eq!(kind(storages.remove_file("/:ctrnand/rw/sys/SecureInfo_A")), denied);
        assert_eq!(kind(storages.mkdir("/:twlnand/new")), denied);
        assert_eq!(kind(storages.create("/:ctrnand/new.bin", None)), denied);
        assert_eq!(kind(storages.rename("/card.txt", "/:ctrnand/card.txt")), denied);
        assert!(root.join("ctr/rw/sys/SecureInfo_A").exists() && !root.join("twl/new").exists());
        storages.mkdir("/made").unwrap();
        let writer = storages.with_nand_writes();
        writer.mkdir("/:twlnand/new").unwrap();
        writer.remove_file("/:ctrnand/rw/sys/SecureInfo_A").unwrap();
        assert!(root.join("twl/new").is_dir() && !root.join("ctr/rw/sys/SecureInfo_A").exists());
        assert!(root.join("sd/made").is_dir());
    }

    #[test]
    fn refuses_nand_without_access_and_paths_it_does_not_know() {
        let Console { root, storages } = console("closed");
        let card = Storages::new(storages.sd.clone());
        assert!(!card.has_nand() && card.has(Storage::Sd) && !card.reaches("/:ctrnand"));
        assert_eq!(kind(card.stat("/:ctrnand/rw/sys/SecureInfo_A")), io::ErrorKind::PermissionDenied);
        assert_eq!(kind(card.with_nand_writes().remove_dir("/:twlnand/sys")), io::ErrorKind::PermissionDenied);
        for path in ["/a:b", "/:other", "relative", "/x/../y"] {
            assert_eq!(kind(storages.with_nand_writes().stat(path)), io::ErrorKind::InvalidInput, "{path}");
        }
        assert!(root.join("twl/sys/log.txt").exists());
    }

    #[test]
    fn the_network_copy_neither_reads_nor_moves_what_identifies_the_console() {
        let Console { root, storages } = console("identifying");
        let network = storages.clone().refusing_identifying().with_nand_writes();
        let carried = |error: io::Error| Failure::carried(&error);
        let key = "/:ctrnand/rw/sys/SecureInfo_A";
        assert_eq!(network.open(key).err().and_then(carried), Some(Failure::UniqueToConsole));
        assert_eq!(network.stat(key).unwrap().size, 10);
        let moves =
            [(key, "/:ctrnand/rw/sys/other"), ("/:ctrnand/rw", "/:ctrnand/moved"), ("/:ctrnand/rw/sys", "/sys")];
        for (from, to) in moves {
            assert_eq!(network.rename(from, to).err().and_then(carried), Some(Failure::UniqueToConsole), "{from}");
        }
        assert!(root.join("ctr/rw/sys/SecureInfo_A").exists() && !root.join("sd/sys").exists());
        assert_eq!(crate::card::read_capped(&network, "/:twlnand/sys/log.txt", 64).unwrap(), b"twl/sys");
        assert_eq!(crate::card::read_capped(&storages, key, 64).unwrap(), b"ctr/rw/sys");
        storages.with_nand_writes().rename(key, "/:ctrnand/rw/sys/kept").unwrap();
        assert!(root.join("ctr/rw/sys/kept").exists());
    }

    #[test]
    fn a_pages_copy_changes_no_file_with_a_secret() {
        let Console { root, storages } = console("sparing");
        std::fs::create_dir_all(root.join("sd/3ds/kgb")).unwrap();
        let spared = [super::super::SETTINGS_FILE, super::super::LAST_LINKS_FILE, super::super::STORES_FILE];
        for path in spared {
            std::fs::write(root.join("sd").join(&path[1..]), b"kept").unwrap();
        }
        let page = storages.sparing_secrets();
        let why = |result: io::Result<()>| result.err().and_then(|error| Failure::carried(&error));
        for path in spared {
            let changes = [
                page.create(path, None).map(drop),
                page.append(path, None).map(drop),
                page.remove_file(path),
                page.shrink(path, 0),
                page.rename(path, "/taken"),
                page.rename("/card.txt", path),
            ];
            for change in changes {
                assert_eq!(why(change), Some(Failure::KeptReadOnly), "{path}");
            }
            assert_eq!(std::fs::read(root.join("sd").join(&path[1..])).unwrap(), b"kept");
        }
        assert_eq!(why(page.rename("/3ds", "/moved")), Some(Failure::KeptReadOnly));
        page.rename("/card.txt", "/3ds/kgb/card.txt").unwrap();
        storages.remove_file(spared[0]).unwrap();
        assert_eq!(why(page.create(spared[0], None).map(drop)), Some(Failure::KeptReadOnly), "nor puts one there");
    }

    #[test]
    fn moves_across_storages_by_copying_and_keeps_room_apart() {
        let Console { root, storages } = console("across");
        let writer = storages.with_nand_writes();
        writer.rename("/:twlnand/sys", "/sys").unwrap();
        assert_eq!(std::fs::read(root.join("sd/sys/log.txt")).unwrap(), b"twl/sys");
        assert!(!root.join("twl/sys").exists());
        writer.rename("/card.txt", "/:ctrnand/card.txt").unwrap();
        assert!(root.join("ctr/card.txt").exists() && !root.join("sd/card.txt").exists());
        assert_eq!(kind(writer.rename("/sys", "/:ctrnand/card.txt")), io::ErrorKind::AlreadyExists);
        assert!(root.join("sd/sys/log.txt").exists());
        writer.rename("/:ctrnand/card.txt", "/:ctrnand/kept.txt").unwrap();
        assert!(root.join("ctr/kept.txt").exists());
        assert_eq!(storages.toward(Storage::TwlNand).space().unwrap(), Space { free: 7, total: 9 });
        assert_eq!(
            kind(Storages::new(storages.sd.clone()).toward(Storage::CtrNand).space()),
            io::ErrorKind::PermissionDenied
        );
    }

    #[test]
    fn reads_and_copies_out_of_the_game_card_but_never_writes_it() {
        let Console { root, storages } = console("game-card");
        std::fs::create_dir_all(root.join("cart")).unwrap();
        std::fs::write(root.join("cart/a.sav"), b"save").unwrap();
        let slot = GameCardSlot::default();
        let storages = storages.with_game_card(slot.clone()).with_nand_writes();
        let card = |path: &str| storages.stat(path).err().and_then(|error| Failure::carried(&error));
        assert_eq!(card("/:gamecard/a.sav"), Some(Failure::GameCardMissing));
        assert!(!storages.has(Storage::GameCard) && !storages.reaches("/:gamecard"));
        slot.set(Some(Arc::new(HostFs::new(root.join("cart")).unwrap().on(Storage::GameCard))));
        assert!(storages.has(Storage::GameCard) && storages.reaches("/:gamecard/a.sav"));
        assert_eq!(storages.stat("/:gamecard/a.sav").unwrap().size, 4);
        files::copy(&storages, "/:gamecard/a.sav", "/a.sav", None).unwrap();
        assert_eq!(std::fs::read(root.join("sd/a.sav")).unwrap(), b"save");
        let refused = |result: io::Result<()>| result.err().and_then(|error| Failure::carried(&error));
        assert_eq!(refused(storages.remove_file("/:gamecard/a.sav")), Some(Failure::GameCardReadOnly));
        assert_eq!(refused(storages.mkdir("/:gamecard/new")), Some(Failure::GameCardReadOnly));
        assert_eq!(refused(storages.rename("/:gamecard/a.sav", "/b.sav")), Some(Failure::GameCardReadOnly));
        assert_eq!(refused(storages.rename("/a.sav", "/:gamecard/a.sav")), Some(Failure::GameCardReadOnly));
        assert!(storages.create("/:gamecard/c.sav", None).is_err());
        assert!(root.join("cart/a.sav").exists() && !root.join("cart/new").exists() && root.join("sd/a.sav").exists());
    }
}
