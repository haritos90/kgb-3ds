//! Save archives in host folders, standing in for the console's.

use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use super::*;
use crate::host::HostFs;
use crate::lock::LockExt;

pub(crate) const GAME: u64 = 0x0004_0000_0012_6300;
pub(crate) const OTHER: u64 = 0x0004_0000_0005_5D00;

/// Containers' first bytes by game.
pub(crate) type Headers = Vec<(u64, Vec<u8>)>;

/// Runs as an archive opens.
pub(crate) type Hook = Box<dyn Fn() + Send + Sync>;

/// What the stand-in counts, and how it fails on purpose.
#[derive(Default)]
pub(crate) struct Knobs {
    pub commits: AtomicU32,
    /// Files created before the next one fails, once.
    pub creates_left: Mutex<Option<usize>>,
    pub fails_commit: AtomicBool,
    /// Games whose secure value is set.
    pub secure: Mutex<Vec<u64>>,
    pub fails_secure: AtomicBool,
    pub on_open: Mutex<Option<Hook>>,
    /// Containers' first bytes by game; none while unreadable here.
    pub headers: Mutex<Option<Headers>>,
    /// Games whose header cannot be read.
    pub header_fails: Mutex<Vec<u64>>,
    pub header_reads: AtomicU32,
    /// Whether system memory's titles will not list.
    pub lacks_nand: AtomicBool,
}

/// Games whose saves are host folders named by ID.
pub(crate) struct Shelf {
    pub root: PathBuf,
    pub titles: Vec<Title>,
    pub knobs: Arc<Knobs>,
}

/// A game on the SD card named `name`.
pub(crate) fn game(id: u64, name: &str) -> Title {
    Title { id, media: Some(Media::Sd), name: name.into(), ..Title::default() }
}

impl Shelf {
    /// `titles` without saves, under a fresh folder `name`.
    pub(crate) fn new(name: &str, titles: Vec<Title>) -> Shelf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/saves-unit").join(name);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        Shelf { root, titles, knobs: Arc::default() }
    }

    pub(crate) fn save(&self, id: u64) -> PathBuf {
        self.root.join(hex(id))
    }

    /// Gives `id` a save holding `files`, by path and bytes.
    pub(crate) fn fill(&self, id: u64, files: &[(&str, &[u8])]) {
        let save = self.save(id);
        std::fs::create_dir_all(&save).unwrap();
        for (path, bytes) in files {
            let at = save.join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            std::fs::write(at, bytes).unwrap();
        }
    }
}

impl Titles for Shelf {
    fn own_title(&self) -> Option<(u64, Media)> {
        None
    }

    fn titles(&self, _names: bool) -> io::Result<Vec<Title>> {
        if self.knobs.lacks_nand.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Other.into());
        }
        Ok(self.titles.clone())
    }

    fn listed(&self, read: &mut dyn FnMut(&[Title])) -> bool {
        self.titles(true).map(|all| read(&all)).is_ok()
    }

    fn listed_on_sd(&self, read: &mut dyn FnMut(&[Title])) -> bool {
        read(&self.titles);
        true
    }

    fn delete_title(&self, _id: u64, _media: Media) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn open_save(&self, title: u64, media: Media) -> io::Result<Box<dyn SaveArchive>> {
        let save = self.save(title);
        if media != Media::Sd || !save.is_dir() {
            return Err(io::ErrorKind::NotFound.into());
        }
        if let Some(hook) = self.knobs.on_open.locked().as_ref() {
            hook();
        }
        Ok(Box::new(Archive { fs: HostFs::new(save)?, knobs: self.knobs.clone() }))
    }

    fn save_header(&self, title: u64, _media: Media) -> io::Result<Vec<u8>> {
        self.knobs.header_reads.fetch_add(1, Ordering::Relaxed);
        let headers = self.knobs.headers.locked();
        let list = headers.as_ref().ok_or(io::ErrorKind::Unsupported)?;
        if self.knobs.header_fails.locked().contains(&title) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let found = list.iter().find(|(id, _)| *id == title);
        found.map(|(_, bytes)| bytes.clone()).ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn delete_secure_value(&self, title: u64) -> io::Result<bool> {
        if self.knobs.fails_secure.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut secure = self.knobs.secure.locked();
        let was = secure.contains(&title);
        secure.retain(|id| *id != title);
        Ok(was)
    }
}

/// One save folder, which counts its commits.
struct Archive {
    fs: HostFs,
    knobs: Arc<Knobs>,
}

impl Fs for Archive {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.fs.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.fs.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.fs.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let mut left = self.knobs.creates_left.locked();
        match left.as_mut() {
            Some(0) => {
                *left = None;
                return Err(io::ErrorKind::StorageFull.into());
            }
            Some(count) => *count -= 1,
            None => {}
        }
        drop(left);
        self.fs.create(path, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.fs.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.fs.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.fs.remove_file(path)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.fs.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.fs.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.fs.space()
    }
}

impl SaveArchive for Archive {
    fn commit(&self) -> io::Result<()> {
        if self.knobs.fails_commit.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Other.into());
        }
        self.knobs.commits.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

fn names(fs: &dyn Fs, path: &str) -> Vec<String> {
    let mut found = Vec::new();
    fs.list(path, &mut |entry| {
        found.push(entry.name);
        true
    })
    .unwrap();
    found
}

/// A shelf of two games with saves and one without.
fn shelf(name: &str) -> (Arc<Shelf>, Saves) {
    let titles = vec![
        game(GAME, "Skyglider: Resort"),
        game(OTHER, "Dash Karts 7"),
        game(0x0004_0000_0009_9900, "Quiet Garden"),
        Title { media: Some(Media::Nand), ..game(0x0004_0000_0007_7700, "Camera Tool") },
        game(0x0004_000E_0012_6300, "Skyglider update"),
    ];
    let shelf = Arc::new(Shelf::new(name, titles));
    shelf.fill(GAME, &[("save.bin", &[7; 12]), ("photos/a.jpg", b"jpg")]);
    shelf.fill(OTHER, &[("main", b"karts")]);
    let saves = Saves::new(shelf.clone());
    (shelf, saves)
}

#[test]
fn lists_each_game_with_save_data_by_its_card_name() {
    let (_, saves) = shelf("list");
    assert_eq!(names(&saves, SAVES_ROOT), ["Skyglider Resort", "Dash Karts 7"]);
    let mut inside = names(&saves, "/:saves/Skyglider Resort");
    // A folder lists its files in any order.
    inside.sort();
    assert_eq!(inside, ["photos", "save.bin"]);
    assert_eq!(names(&saves, "/:saves/skyglider resort/photos"), ["a.jpg"]);
    let top = saves.stat("/:saves/Dash Karts 7").unwrap();
    assert!(top.is_folder && top.name == "Dash Karts 7");
    assert_eq!(saves.stat("/:saves/Skyglider Resort/save.bin").unwrap().size, 12);
    let mut file = saves.open("/:saves/Dash Karts 7/main").unwrap();
    let mut buffer = [0; 8];
    assert_eq!((file.size(), file.read_at(0, &mut buffer).unwrap()), (5, 5));
    assert!(saves.stat(SAVES_ROOT).unwrap().is_folder);
    let kind = |path: &str| saves.stat(path).unwrap_err().kind();
    assert_eq!(kind("/:saves/Quiet Garden"), io::ErrorKind::NotFound);
    assert_eq!(kind("/:saves/Camera Tool"), io::ErrorKind::NotFound);
    assert_eq!(kind("/:saves/Dash Karts 7/../x"), io::ErrorKind::InvalidInput);
    assert_eq!(kind("/save.bin"), io::ErrorKind::PermissionDenied);
    assert!(saves.open(SAVES_ROOT).is_err() && saves.space().is_err());
}

#[test]
fn saves_are_listed_and_found_while_system_memorys_titles_will_not_list() {
    let (shelf, saves) = shelf("sd-alone");
    shelf.knobs.lacks_nand.store(true, Ordering::Relaxed);
    assert_eq!(names(&saves, SAVES_ROOT), ["Skyglider Resort", "Dash Karts 7"]);
    assert_eq!(find(shelf.as_ref(), GAME).unwrap().folder, "Skyglider Resort");
}

#[test]
fn shared_and_empty_names_take_the_id() {
    let titles = [game(GAME, "Twin Peaks"), game(OTHER, "twin peaks"), game(0x0004_0000_0001_0000, " ?")];
    let folders: Vec<String> = games(&titles).into_iter().map(|game| game.folder).collect();
    assert_eq!(folders, ["Twin Peaks (0004000000126300)", "twin peaks (0004000000055D00)", "0004000000010000"]);
    assert_eq!(games(&titles)[2].name, " ?");
    assert_eq!(games(&[game(GAME, "")])[0].name, "0004000000126300");
}

#[test]
fn refuses_every_change_and_leaves_the_save_alone() {
    let (shelf, saves) = shelf("refuse");
    let file = "/:saves/Skyglider Resort/save.bin";
    let refused = |result: io::Result<()>| Failure::carried(&result.unwrap_err());
    assert_eq!(refused(saves.remove_file(file)), Some(Failure::SavesReadOnly));
    assert_eq!(refused(saves.remove_dir("/:saves/Skyglider Resort/photos")), Some(Failure::SavesReadOnly));
    assert_eq!(refused(saves.mkdir("/:saves/Skyglider Resort/new")), Some(Failure::SavesReadOnly));
    assert_eq!(refused(saves.rename(file, "/:saves/Skyglider Resort/b.bin")), Some(Failure::SavesReadOnly));
    assert_eq!(refused(saves.shrink(file, 1)), Some(Failure::SavesReadOnly));
    let carried = |result: io::Result<Box<dyn FileWrite>>| result.err().and_then(|error| Failure::carried(&error));
    assert_eq!(carried(saves.create(file, None)), Some(Failure::SavesReadOnly));
    assert_eq!(carried(saves.append(file, None)), Some(Failure::SavesReadOnly));
    assert_eq!(std::fs::read(shelf.save(GAME).join("save.bin")).unwrap(), [7; 12]);
    assert!(!shelf.save(GAME).join("new").exists() && shelf.save(GAME).join("photos/a.jpg").exists());
    assert_eq!(shelf.knobs.commits.load(Ordering::Relaxed), 0);
}
