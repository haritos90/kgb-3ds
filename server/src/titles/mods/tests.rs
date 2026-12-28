use std::path::PathBuf;

use super::*;
use crate::config::{Settings, UndoSpace};
use crate::host::{HostFs, HostSystem};
use crate::platform::{Entry, FileRead, FileWrite, Space};
use crate::platform::{Media, Title};
use crate::state::{Finished, JobEnd};
use crate::undo;

const KEPT: u64 = 0x0004_0000_0012_6300;
const GONE: u64 = 0x0004_0000_0005_5D00;
const UPDATED: u64 = 0x0004_0000_0019_4F00;
const ON_CARD: u64 = 0x0004_0000_0003_0800;
const HOME_MENU: u64 = 0x0004_0030_0000_8F02;

/// Mods `folders` on a fresh card, two files each.
fn card(name: &str, folders: &[&str]) -> (PathBuf, HostFs) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/mods-unit").join(name);
    let _ = std::fs::remove_dir_all(&root);
    for folder in folders {
        let at = root.join("luma/titles").join(folder);
        std::fs::create_dir_all(at.join("romfs/sound")).unwrap();
        std::fs::write(at.join("code.ips"), [1u8; 100]).unwrap();
        std::fs::write(at.join("romfs/sound/theme.bcstm"), [2u8; 1000]).unwrap();
    }
    std::fs::create_dir_all(&root).unwrap();
    let fs = HostFs::new(&root).unwrap();
    (root, fs)
}

fn console(installed: &[u64]) -> HostSystem {
    let system = HostSystem::default();
    installed.iter().for_each(|id| system.add_title(Title { id: *id, media: Some(Media::Sd), ..Title::default() }));
    system
}

fn titles(found: &[Mods]) -> Vec<u64> {
    found.iter().map(|mods| mods.title).collect()
}

#[test]
fn only_folders_named_by_a_title_id_count_with_all_they_hold() {
    let names = ["0004000000126300", "0004000000055d00", "notes", "000400000012630", "0004000000126300.bak"];
    let (root, fs) = card("names", &names);
    std::fs::write(root.join("luma/titles/0004000000194F00"), b"a file, not a folder").unwrap();
    let found = scan(&fs).unwrap();
    assert_eq!(titles(&found), [GONE, KEPT]);
    assert_eq!(found[0].path, "/luma/titles/0004000000055d00");
    assert!(found.iter().all(|mods| mods.bytes == 1100), "{found:?}");
}

#[test]
fn no_mods_folder_lists_nothing() {
    let (_, fs) = card("none", &[]);
    assert!(scan(&fs).unwrap().is_empty());
}

#[test]
fn a_folder_is_unused_only_when_no_part_of_its_game_is_anywhere() {
    let folders = ["0004000000126300", "0004000000055D00", "0004000000194F00", "0004000000030800", "0004003000008F02"];
    let (_, fs) = card("unused", &folders);
    let update = title_id::with_high(UPDATED, title_id::UPDATE);
    let system = console(&[KEPT, update]);
    let found = scan(&fs).unwrap();
    assert_eq!(titles(&unused(&system, &found).unwrap()), [ON_CARD, GONE]);
    system.add_title(Title { id: ON_CARD, media: Some(Media::GameCard), ..Title::default() });
    assert_eq!(titles(&unused(&system, &found).unwrap()), [GONE]);
    assert!(!titles(&unused(&console(&[]), &found).unwrap()).contains(&HOME_MENU));
}

/// How the jobs of `subject` ended, with their undo entries.
fn ends(state: &State, subject: &Subject) -> Vec<(JobEnd, Option<u32>)> {
    let ended = |finished: Finished| match finished {
        Finished::Job(job) if job.job.subject == *subject => Some((job.end, job.undo)),
        _ => None,
    };
    state.finished().into_iter().filter_map(ended).collect()
}

#[test]
fn the_sweep_moves_folders_into_the_undo_space_and_undo_brings_them_back() {
    let (root, fs) = card("sweep", &["0004000000055D00", "0004000000194F00"]);
    let state = State::new(Settings::default());
    let folders: Vec<String> = scan(&fs).unwrap().into_iter().map(|mods| mods.path).collect();
    let others = ["/luma/titles/notes".to_string(), "/luma/plugins/0004000000055D00".to_string()];
    remove(&console(&[]), &fs, &state, &[folders.clone(), others.to_vec()].concat(), true);
    assert!(!root.join("luma/titles/0004000000055D00").exists() && !root.join("luma/titles/0004000000194F00").exists());
    let [(JobEnd::Done, Some(id))] = ends(&state, &Subject::UnusedMods)[..] else { panic!() };
    undo::restore(&fs, &state, id).unwrap();
    let theme = root.join("luma/titles/0004000000055D00/romfs/sound/theme.bcstm");
    assert_eq!(std::fs::read(theme).unwrap(), [2u8; 1000]);
}

#[test]
fn told_there_is_no_way_back_the_sweep_deletes_forever() {
    let (root, fs) = card("forever", &["0004000000055D00"]);
    let state = State::new(Settings { undo_space: UndoSpace::OFF, ..Settings::default() });
    assert!(!undo_keeps(&state, &scan(&fs).unwrap()));
    remove(&console(&[]), &fs, &state, &["/luma/titles/0004000000055D00".to_string()], false);
    assert!(!root.join("luma/titles/0004000000055D00").exists());
    assert!(matches!(ends(&state, &Subject::UnusedMods)[..], [(JobEnd::Done, None)]));
}

#[test]
fn mods_of_a_game_installed_since_the_list_was_read_stay() {
    let (root, fs) = card("since", &["0004000000055D00", "0004000000194F00"]);
    let (system, state) = (console(&[]), State::new(Settings::default()));
    let listed = paths_of(&unused(&system, &scan(&fs).unwrap()).unwrap());
    assert_eq!(listed.len(), 2);
    system.add_title(Title { id: GONE, media: Some(Media::Sd), ..Title::default() });
    assert_eq!(remove(&system, &fs, &state, &listed, true), 1);
    let is_there = |folder: &str| root.join("luma/titles").join(folder).exists();
    assert_eq!((is_there("0004000000055D00"), is_there("0004000000194F00")), (true, false));
    assert_eq!(remove(&system, &fs, &state, &listed[..1], false), 1);
    assert!(is_there("0004000000055D00"));
    assert_eq!(ends(&state, &Subject::UnusedMods).len(), 1);
}

/// Uninstalls `GONE` with the mods tick as given.
fn uninstalled(name: &str, is_ticked: bool) -> (PathBuf, HostFs, Arc<State>) {
    let (root, fs) = card(name, &["0004000000055D00"]);
    let (system, state) = (console(&[GONE]), State::new(Settings::default()));
    let part = Removal { id: GONE, media: Media::Sd, size: 0, name: "Game".into() };
    let mods = is_ticked.then_some("/luma/titles/0004000000055D00");
    uninstall_with(&system, &fs, &state, "Game", &[part], mods).unwrap();
    assert!(system.titles(false).unwrap().is_empty());
    (root, fs, state)
}

#[test]
fn the_uninstall_tick_deletes_the_mods_folder_through_the_undo_space() {
    let (root, fs, state) = uninstalled("tick-on", true);
    let folder = root.join("luma/titles/0004000000055D00");
    assert!(!folder.exists());
    let subject = Subject::Path("/luma/titles/0004000000055D00".into());
    let [(JobEnd::Done, Some(id))] = ends(&state, &subject)[..] else { panic!() };
    undo::restore(&fs, &state, id).unwrap();
    assert!(folder.join("code.ips").exists());
}

#[test]
fn without_the_tick_the_mods_folder_stays() {
    let (root, _, state) = uninstalled("tick-off", false);
    assert!(root.join("luma/titles/0004000000055D00/code.ips").exists());
    assert!(ends(&state, &Subject::Path("/luma/titles/0004000000055D00".into())).is_empty());
}

#[test]
fn a_tick_for_a_folder_gone_meanwhile_starts_no_job() {
    let (root, fs) = card("gone", &[]);
    let (system, state) = (console(&[]), State::new(Settings::default()));
    uninstall_with(&system, &fs, &state, "Game", &[], Some("/luma/titles/0004000000055D00")).unwrap();
    assert!(state.finished().is_empty() && !root.join("luma").exists());
}

#[test]
fn a_part_left_installed_keeps_the_mods_folder() {
    let (root, fs) = card("left", &["0004000000055D00"]);
    let (system, state) = (console(&[]), State::new(Settings::default()));
    let part = Removal { id: GONE, media: Media::Sd, size: 0, name: "Game".into() };
    assert!(uninstall_with(&system, &fs, &state, "Game", &[part], Some("/luma/titles/0004000000055D00")).is_err());
    assert!(root.join("luma/titles/0004000000055D00").exists());
}

/// A card whose moves into the undo space fail.
struct Stubborn(HostFs);

impl Fs for Stubborn {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.0.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.0.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.0.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.0.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.0.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.0.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.0.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.0.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let is_into = |path: &str| paths::is_inside(card::dirs::UNDO, path);
        if is_into(to) && !is_into(from) {
            Err(io::ErrorKind::PermissionDenied.into())
        } else {
            self.0.rename(from, to)
        }
    }
    fn space(&self) -> io::Result<Space> {
        self.0.space()
    }
}

fn paths_of(found: &[Mods]) -> Vec<String> {
    found.iter().map(|mods| mods.path.clone()).collect()
}

#[test]
fn mods_larger_than_the_undo_space_stay_when_undo_was_promised() {
    let (root, fs) = card("too-big", &["0004000000055D00"]);
    let state = State::new(Settings { undo_space: UndoSpace::ALL[1], ..Settings::default() });
    let folder = root.join("luma/titles/0004000000055D00");
    std::fs::File::create(folder.join("romfs.bin")).unwrap().set_len(65 << 20).unwrap();
    let found = scan(&fs).unwrap();
    assert!(!undo_keeps(&state, &found), "the question warns, and uninstall offers no tick");
    remove(&console(&[]), &fs, &state, &paths_of(&found), true);
    assert!(folder.join("romfs.bin").exists());
    assert!(matches!(ends(&state, &Subject::UnusedMods)[..], [(JobEnd::Failed(_), None)]));
}

#[test]
fn a_folder_that_cannot_move_into_the_undo_space_stays() {
    let (root, fs) = card("stubborn", &["0004000000055D00", "0004000000194F00"]);
    let (fs, state) = (Stubborn(fs), State::new(Settings::default()));
    let found = scan(&fs).unwrap();
    assert!(undo_keeps(&state, &found));
    remove(&console(&[]), &fs, &state, &paths_of(&found), true);
    let is_there = |name: &str| root.join("luma/titles").join(name).join("code.ips").exists();
    assert!(is_there("0004000000055D00") && is_there("0004000000194F00"));
    assert!(matches!(ends(&state, &Subject::UnusedMods)[..], [(JobEnd::Failed(_), None)]));
}

/// A console that cancels work right after removing a title.
struct Stopping {
    inner: HostSystem,
    state: Arc<State>,
    is_closing: bool,
}

impl Titles for Stopping {
    fn own_title(&self) -> Option<(u64, Media)> {
        self.inner.own_title()
    }
    fn titles(&self, reads_names: bool) -> io::Result<Vec<Title>> {
        self.inner.titles(reads_names)
    }
    fn delete_title(&self, id: u64, media: Media) -> io::Result<()> {
        self.inner.delete_title(id, media)?;
        if self.is_closing {
            self.state.begin_closing();
        }
        self.state.cancel_all();
        Ok(())
    }
}

/// Records whether work stays writing while checking mods.
struct Watching {
    inner: HostFs,
    state: Arc<State>,
    saw_writing: std::sync::atomic::AtomicBool,
}

impl Fs for Watching {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        if path == "/luma/titles/0004000000055D00" && self.state.is_writing() {
            self.saw_writing.store(true, std::sync::atomic::Ordering::Relaxed);
        }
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
        self.inner.space()
    }
}

#[test]
fn a_cancelled_or_closing_uninstall_leaves_the_mods_folder_alone() {
    let mods = Some("/luma/titles/0004000000055D00");
    let part = || Removal { id: GONE, media: Media::Sd, size: 0, name: "Game".into() };
    let rows = |state: &State| -> Vec<(Kind, JobEnd)> {
        state
            .finished()
            .into_iter()
            .filter_map(|item| match item {
                Finished::Job(ended) => Some((ended.job.kind, ended.end)),
                Finished::Install(_) => None,
            })
            .collect()
    };
    for (name, is_closing) in [("cancel-only", false), ("cancel-closing", true)] {
        let (root, fs) = card(name, &["0004000000055D00"]);
        let state = State::new(Settings::default());
        let system = Stopping { inner: console(&[GONE]), state: state.clone(), is_closing };
        uninstall_with(&system, &fs, &state, "Game", &[part()], mods).unwrap();
        assert!(root.join("luma/titles/0004000000055D00/code.ips").exists(), "{name}: mods deleted");
        assert_eq!(rows(&state), [(Kind::Uninstall, JobEnd::Cancelled)], "{name}");
    }
    // Closing alone skips a mods-only removal too.
    let (root, fs) = card("closing-mods-only", &["0004000000055D00"]);
    let (system, state) = (console(&[]), State::new(Settings::default()));
    state.begin_closing();
    uninstall_with(&system, &fs, &state, "Game", &[], mods).unwrap();
    assert!(root.join("luma/titles/0004000000055D00/code.ips").exists() && state.finished().is_empty());
    // Uncancelled, writing stays true across the handoff into mods delete.
    let (root, fs) = card("mods-handoff", &["0004000000055D00"]);
    let (system, state) = (console(&[GONE]), State::new(Settings::default()));
    let watched = Watching { inner: fs, state: state.clone(), saw_writing: std::sync::atomic::AtomicBool::new(false) };
    uninstall_with(&system, &watched, &state, "Game", &[part()], mods).unwrap();
    assert!(!root.join("luma/titles/0004000000055D00").exists());
    assert!(watched.saw_writing.load(std::sync::atomic::Ordering::Relaxed), "writing dropped before mods delete");
    assert_eq!(rows(&state), [(Kind::Uninstall, JobEnd::Done), (Kind::Delete, JobEnd::Done)]);
}
