//! A link's room: free space alone, never the undo space.

use std::io;
use std::path::Path;

use super::*;
use crate::platform::{Entry, FileRead, FileWrite, Fs};
use crate::undo::{self, Item, Keeping};

const MB: u64 = 1 << 20;
const GB: u64 = 1 << 30;

/// A card: free room is its capacity less its contents.
struct Capped {
    inner: HostFs,
    root: PathBuf,
    capacity: u64,
    /// The package installed on it.
    installed: Arc<Mutex<Vec<u8>>>,
}

fn used(path: &Path) -> u64 {
    let each = |entry: std::fs::DirEntry| match entry.metadata() {
        Ok(meta) if meta.is_dir() => used(&entry.path()),
        Ok(meta) => meta.len(),
        Err(_) => 0,
    };
    std::fs::read_dir(path).map_or(0, |list| list.filter_map(std::result::Result::ok).map(each).sum())
}

impl Fs for Capped {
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
        self.inner.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        let used = used(&self.root) + self.installed.lock().unwrap().len() as u64;
        Ok(Space { free: self.capacity.saturating_sub(used), total: self.capacity })
    }
}

/// Sets aside a sparse file of `bytes` at `path`.
fn sized(root: &Path, path: &str, bytes: u64) {
    let at = root.join(path.trim_start_matches('/'));
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::File::create(at).unwrap().set_len(bytes).unwrap();
}

/// A card of `capacity`, undo holding `kept` files of `each`.
fn capped(name: &str, capacity: u64, kept: usize, each: u64) -> (Rig, Arc<Capped>) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit").join(format!("room-{name}"));
    std::fs::remove_dir_all(&root).ok();
    let mut system = HostSystem::default();
    system.info.ip = OWN.into();
    let system = Arc::new(system);
    let (inner, installed) = (HostFs::new(&root).unwrap(), system.installed.clone());
    let fs = Arc::new(Capped { inner, root: root.clone(), capacity, installed });
    let state = State::new(Settings::default());
    for n in 0..kept {
        let path = format!("/old{n}.bin");
        sized(&root, &path, each);
        let item = Item::stored(undo::Kind::Deleted, &path, false, each);
        let mut keeping = Keeping::plan(fs.as_ref(), &state, u64::MAX, vec![item]).unwrap().unwrap();
        keeping.store(0).unwrap();
        keeping.close(None).unwrap();
    }
    let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
    (Rig { installer, system, state, root, fs: fs.clone() }, fs)
}

/// The undo space's entries, oldest first.
fn kept(rig: &Rig, fs: &Capped) -> Vec<u32> {
    undo::entries(fs, &rig.state).unwrap().iter().map(|entry| entry.id).collect()
}

#[test]
fn a_program_stated_past_the_free_room_ends_sd_full_with_undo_kept() {
    let (rig, fs) = capped("program", 100 * MB, 3, 20 * MB);
    let before = kept(&rig, &fs);
    rig.body(&format!("{SITE}/tool.3dsx"), &program(64), Some(90 * MB));
    rig.send(&format!("{SITE}/tool.3dsx"));
    assert_eq!(rig.failure("tool.3dsx"), Some(Failure::SdFull));
    assert!(!rig.exists("/3ds/tool.3dsx") && !rig.exists("/3ds/tool.3dsx.kgb-part"));
    assert_eq!(kept(&rig, &fs), before);
}

#[test]
fn a_package_past_the_free_room_ends_sd_full_with_undo_kept() {
    let (rig, fs) = capped("package", 100 * MB, 3, 20 * MB);
    let before = kept(&rig, &fs);
    let mut head = cia(TITLE);
    head.resize(0x4000, 0);
    rig.body(&format!("{SITE}/stated.cia"), &head, Some(90 * MB));
    rig.body(&format!("{SITE}/promised.cia"), &promising(90 * MB), None);
    rig.send(&format!("{SITE}/stated.cia\n{SITE}/promised.cia"));
    assert_eq!(rig.failure("stated.cia"), Some(Failure::SdFull));
    assert_eq!(rig.failure("promised.cia"), Some(Failure::SdFull));
    assert!(rig.installed().is_empty());
    assert_eq!(kept(&rig, &fs), before);
}

#[test]
fn each_kind_meets_its_own_bound_before_any_room_question() {
    // A full card: asked first, room would answer sd_full.
    let (rig, fs) = capped("bounds", 60 * MB, 3, 20 * MB);
    let before = kept(&rig, &fs);
    rig.body(&format!("{SITE}/icon.smdh"), &homebrew(*b"SMDH", 0x36C0), Some(90 * MB));
    rig.body(&format!("{SITE}/huge.3dsx"), &program(64), Some(5 * GB));
    rig.body(&format!("{SITE}/big.tik"), &ticket(TITLE), Some(2 * MB));
    rig.send(&format!("{SITE}/icon.smdh\n{SITE}/huge.3dsx\n{SITE}/big.tik"));
    for name in ["icon.smdh", "huge.3dsx", "big.tik"] {
        assert_eq!(rig.failure(name), Some(Failure::TooLarge), "{name}");
    }
    assert_eq!(kept(&rig, &fs), before);
}

#[test]
fn a_link_within_the_free_room_installs_with_a_full_undo_space_untouched() {
    let (rig, fs) = capped("fits", 4 * GB, 3, 44 * MB);
    let before = kept(&rig, &fs);
    rig.body(&format!("{SITE}/tool.3dsx"), &program(64), Some(64));
    rig.body(&format!("{SITE}/app.cia"), &cia(TITLE), None);
    rig.send(&format!("{SITE}/tool.3dsx\n{SITE}/app.cia"));
    assert_eq!((rig.failure("tool.3dsx"), rig.failure("app.cia")), (None, None));
    assert_eq!(rig.installed(), [TITLE]);
    assert_eq!(kept(&rig, &fs), before);
}

#[test]
fn a_program_a_link_replaces_goes_to_undo_and_the_oldest_leaves_past_the_limit() {
    let (rig, fs) = capped("replaced", 4 * GB, 3, 40 * MB);
    let before = kept(&rig, &fs);
    sized(&rig.root, "/3ds/tool.3dsx", 20 * MB);
    rig.body(&format!("{SITE}/tool.3dsx"), &program(64), Some(64));
    rig.send(&format!("{SITE}/tool.3dsx"));
    assert_eq!(rig.failure("tool.3dsx"), None);
    assert_eq!(std::fs::read(rig.root.join("3ds/tool.3dsx")).unwrap(), program(64));
    // Past the space's limit the oldest leaves, as for uploads.
    let after = undo::entries(fs.as_ref(), &rig.state).unwrap();
    let ids: Vec<u32> = after.iter().map(|entry| entry.id).collect();
    assert_eq!(ids[..2], before[1..]);
    let newest = after.last().unwrap();
    assert_eq!((newest.items[0].kind, newest.items[0].path.as_str()), (undo::Kind::Replaced, "/3ds/tool.3dsx"));
}

#[test]
fn a_card_install_still_takes_room_from_undo_where_a_link_does_not() {
    let (rig, fs) = capped("card", 12 * MB, 3, 2 * MB);
    let mut package = cia(TITLE);
    package.resize(usize::try_from(5 * MB).unwrap(), 0);
    std::fs::write(rig.root.join("big.cia"), &package).unwrap();
    rig.body(&format!("{SITE}/big.cia"), &package[..0x4000], Some(5 * MB));
    rig.send(&format!("{SITE}/big.cia"));
    assert_eq!(rig.failure("big.cia"), Some(Failure::SdFull));
    assert_eq!(kept(&rig, &fs).len(), 3);
    rig.installer.install_file("/big.cia", "big.cia", false).unwrap();
    rig.settle();
    assert_eq!(rig.failure("big.cia"), None);
    assert_eq!(rig.installed(), [TITLE]);
    assert_eq!(kept(&rig, &fs).len(), 0, "the entries made room");
}
