//! The inserted game card: save data and RomFS, never changed.

use std::io;
use std::sync::{Arc, RwLock};

use super::{Storage, within};
use crate::failure::Failure;
use crate::lock::RwLockExt;
use crate::paths;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};

/// The folders of a 3DS card, one per part.
pub const SAVE_FOLDER: &str = "Save data";
pub const ROMFS_FOLDER: &str = "RomFS";

/// The refusal of every change on the card.
pub(super) fn read_only() -> io::Error {
    Failure::GameCardReadOnly.io(io::ErrorKind::PermissionDenied)
}

fn folder(name: &str) -> Entry {
    Entry { name: name.to_string(), is_folder: true, size: 0, mtime: None, is_hidden: false }
}

/// A path inside the card.
enum Place<'a> {
    Top,
    In { part: &'a dyn Fs, within: &'a str },
}

/// A card's readable parts; a DS card has none.
pub struct GameCard {
    save: Option<Arc<dyn Fs>>,
    romfs: Option<Arc<dyn Fs>>,
}

impl GameCard {
    pub fn new(save: Option<Arc<dyn Fs>>, romfs: Option<Arc<dyn Fs>>) -> GameCard {
        GameCard { save, romfs }
    }

    /// Each part there is, by its folder's name.
    fn parts(&self) -> impl Iterator<Item = (&'static str, &dyn Fs)> {
        let all = [(SAVE_FOLDER, &self.save), (ROMFS_FOLDER, &self.romfs)];
        all.into_iter().filter_map(|(name, part)| part.as_deref().map(|part| (name, part)))
    }

    fn place<'a>(&'a self, path: &'a str) -> io::Result<Place<'a>> {
        let inner = within(Storage::GameCard, path)?;
        let rest = inner.strip_prefix('/').unwrap_or(inner);
        if rest.is_empty() {
            return Ok(Place::Top);
        }
        let (name, below) = rest.find('/').map_or((rest, "/"), |at| (&rest[..at], &rest[at..]));
        let part = self.parts().find(|(each, _)| *each == name).map(|(_, part)| part);
        let part = part.ok_or_else(|| Failure::NotFound.io(io::ErrorKind::NotFound))?;
        Ok(Place::In { part, within: below })
    }
}

impl Fs for GameCard {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        let name = paths::name(path);
        match self.place(path)? {
            Place::Top => Ok(folder(name)),
            Place::In { part, within } => Ok(Entry { name: name.to_string(), ..part.stat(within)? }),
        }
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        match self.place(path)? {
            Place::Top => {
                for (name, _) in self.parts() {
                    if !each(folder(name)) {
                        break;
                    }
                }
                Ok(())
            }
            Place::In { part, within } => part.list(within, each),
        }
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        match self.place(path)? {
            Place::Top => Err(Failure::NotAFile.io(io::ErrorKind::IsADirectory)),
            Place::In { part, within } => part.open(within),
        }
    }

    fn create(&self, _path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        Err(read_only())
    }

    fn append(&self, _path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        Err(read_only())
    }

    fn mkdir(&self, _path: &str) -> io::Result<()> {
        Err(read_only())
    }

    fn remove_file(&self, _path: &str) -> io::Result<()> {
        Err(read_only())
    }

    fn remove_dir(&self, _path: &str) -> io::Result<()> {
        Err(read_only())
    }

    fn rename(&self, _from: &str, _to: &str) -> io::Result<()> {
        Err(read_only())
    }

    fn space(&self) -> io::Result<Space> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// The inserted game card's files; every copy shares one.
#[derive(Clone, Default)]
pub struct GameCardSlot(Arc<RwLock<Option<Arc<dyn Fs>>>>);

impl GameCardSlot {
    /// Holds `card`, or nothing once the card is out.
    pub fn set(&self, card: Option<Arc<dyn Fs>>) {
        *self.0.write_locked() = card;
    }

    pub fn current(&self) -> Option<Arc<dyn Fs>> {
        self.0.read_locked().clone()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::host::HostFs;

    const SAVE: &str = "/:gamecard/Save data/00000001.sav";

    /// A save folder and a RomFS stand-in on the host.
    fn parts(name: &str) -> (PathBuf, Arc<dyn Fs>, Arc<dyn Fs>) {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/game-card-unit").join(name);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("save")).unwrap();
        std::fs::create_dir_all(root.join("romfs/sound")).unwrap();
        std::fs::write(root.join("save/00000001.sav"), [1u8; 12]).unwrap();
        std::fs::write(root.join("romfs/sound/bgm.bcstm"), b"music").unwrap();
        let host = |part: &str| -> Arc<dyn Fs> { Arc::new(HostFs::new(root.join(part)).unwrap()) };
        let (save, romfs) = (host("save"), host("romfs"));
        (root, save, romfs)
    }

    fn names(card: &GameCard, path: &str) -> Vec<String> {
        let mut found = Vec::new();
        card.list(path, &mut |entry| {
            found.push(entry.name);
            true
        })
        .unwrap();
        found
    }

    #[test]
    fn shows_each_part_as_a_folder_and_reads_through() {
        let (_, save, romfs) = parts("read");
        let card = GameCard::new(Some(save.clone()), Some(romfs.clone()));
        assert_eq!(names(&card, "/:gamecard"), [SAVE_FOLDER, ROMFS_FOLDER]);
        assert_eq!(names(&card, "/:gamecard/RomFS"), ["sound"]);
        assert_eq!(names(&card, "/:gamecard/RomFS/sound"), ["bgm.bcstm"]);
        let top = card.stat("/:gamecard/Save data").unwrap();
        assert_eq!((top.name.as_str(), top.is_folder), (SAVE_FOLDER, true));
        assert_eq!(card.stat(SAVE).unwrap().size, 12);
        assert_eq!(card.open("/:gamecard/RomFS/sound/bgm.bcstm").unwrap().size(), 5);
        assert!(card.stat("/:gamecard").unwrap().is_folder);
        let kind = |path: &str| card.stat(path).unwrap_err().kind();
        assert_eq!(kind("/:gamecard/Other"), io::ErrorKind::NotFound);
        assert_eq!(kind("/:gamecard/Save data/none.sav"), io::ErrorKind::NotFound);
        assert_eq!(kind("/save/00000001.sav"), io::ErrorKind::PermissionDenied);
        assert_eq!(card.open("/:gamecard").err().map(|error| error.kind()), Some(io::ErrorKind::IsADirectory));
        assert_eq!(names(&GameCard::new(None, Some(romfs)), "/:gamecard"), [ROMFS_FOLDER]);
        assert!(names(&GameCard::new(None, None), "/:gamecard").is_empty());
        let mut first = Vec::new();
        GameCard::new(Some(save), None)
            .list("/:gamecard", &mut |entry| {
                first.push(entry.name);
                false
            })
            .unwrap();
        assert_eq!(first, [SAVE_FOLDER]);
    }

    #[test]
    fn refuses_every_change_and_leaves_the_parts_alone() {
        let (root, save, romfs) = parts("refuse");
        let card = GameCard::new(Some(save), Some(romfs));
        let refused = |result: io::Result<()>| Failure::carried(&result.unwrap_err());
        assert_eq!(refused(card.remove_file(SAVE)), Some(Failure::GameCardReadOnly));
        assert_eq!(refused(card.remove_dir("/:gamecard/RomFS/sound")), Some(Failure::GameCardReadOnly));
        assert_eq!(refused(card.mkdir("/:gamecard/Save data/new")), Some(Failure::GameCardReadOnly));
        assert_eq!(refused(card.rename(SAVE, "/:gamecard/Save data/b.sav")), Some(Failure::GameCardReadOnly));
        assert!(card.create(SAVE, None).is_err() && card.append(SAVE, None).is_err() && card.space().is_err());
        assert_eq!(std::fs::read(root.join("save/00000001.sav")).unwrap(), [1u8; 12]);
        assert!(!root.join("save/new").exists() && root.join("romfs/sound/bgm.bcstm").exists());
    }

    #[test]
    fn every_copy_of_the_slot_sees_the_card_come_and_go() {
        let (_, save, _) = parts("slot");
        let slot = GameCardSlot::default();
        let copy = slot.clone();
        assert!(copy.current().is_none());
        slot.set(Some(Arc::new(GameCard::new(Some(save), None))));
        assert!(copy.current().is_some_and(|card| card.stat(SAVE).is_ok()));
        slot.set(None);
        assert!(copy.current().is_none());
    }
}
