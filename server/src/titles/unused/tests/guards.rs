//! Ticket copies stay whatever Files lands or names.

use super::*;
use crate::failure::Failure;
use crate::files::{self, Arrival, Job as FileJob, Replacing};
use crate::platform::{Entry as Found, FileRead, FileWrite, Fs, Space};
use crate::state::Reach;
use crate::storage::{Change, OnClash};
use crate::undo;

fn space(name: &str) -> PathBuf {
    root(name).join(&crate::card::dirs::UNDO[1..])
}

/// Sweeps ticket 6 away; its entry's id.
fn swept(name: &str) -> (Console, HostFs, Arc<State>, u32) {
    let console = Console::with(&[], &[(BOUGHT, 6, OWN), (BOUGHT, 7, OWN)]);
    let (fs, state) = card(name, &Settings::default());
    remove(&console, &fs, &state, &[tied(BOUGHT, 6, OWN)]).unwrap();
    assert_eq!(console.ids(), [7]);
    let id = undo::entries(&fs, &state).unwrap()[0].id;
    (console, fs, state, id)
}

/// Undo still installs ticket 6 from its copy.
fn undone(console: &Console, fs: &HostFs, state: &Arc<State>, id: u32) {
    undo::restore_job(fs, state, console, id, None).unwrap();
    assert_eq!(console.ids(), [6, 7]);
}

/// A folder `folder` holding one file, as a backup might.
fn backup(name: &str, folder: &str) -> String {
    let dir = root(name).join("backup").join(folder);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("note.txt"), b"old").unwrap();
    format!("/backup/{folder}")
}

#[test]
fn a_paste_or_move_over_the_apps_or_undo_folder_is_refused() {
    let name = "guard-clash";
    let (console, fs, state, id) = swept(name);
    let landings = [(FileJob::Copy, backup(name, "kgb"), "/3ds"), (FileJob::Move, backup(name, "undo"), "/3ds/kgb")];
    for (job, source, target) in landings {
        let (sources, on_clash) = (vec![source], OnClash::Replace);
        let change = match job {
            FileJob::Copy => Change::Copy { sources: sources.clone(), target: target.into(), on_clash },
            _ => Change::Move { sources: sources.clone(), target: target.into(), on_clash },
        };
        assert!(change.touches_undo(), "the console refuses {change:?}");
        files::run_as(
            files::begin(&state, job, &sources, Reach::Anywhere),
            &fs,
            &state,
            job,
            &sources,
            target,
            on_clash,
        );
        assert!(space(name).join(id.to_string()).join("0").exists(), "{target}");
    }
    undone(&console, &fs, &state, id);
}

#[test]
fn a_replacement_landing_on_the_undo_space_is_refused() {
    let name = "guard-replace";
    let (console, fs, state, id) = swept(name);
    let part = backup(name, "new");
    let active = files::begin(&state, FileJob::Move, std::slice::from_ref(&part), Reach::Anywhere);
    let at = Replacing { fs: &fs, card: Some(&fs), state: &state, transfer: &active.transfer, moved_from: None };
    for path in ["/3ds", "/3ds/KGB", "/3ds/kgb/undo", "/3ds/kgb/undo/1"] {
        let refused = files::replace(&at, path, Arrival::Renamed(&part)).unwrap_err();
        assert_eq!(Failure::of_io(&refused), Failure::UndoPrivate, "{path}");
    }
    assert!(root(name).join("backup/new/note.txt").exists());
    undone(&console, &fs, &state, id);
}

#[test]
fn a_dotted_path_into_the_undo_space_is_refused_and_keeps_the_copies() {
    let name = "guard-dot";
    let (console, fs, state, id) = swept(name);
    for path in [format!("/3ds/./kgb/undo/{id}"), format!("/3ds/kgb/undo./{id}"), format!("/3DS//Kgb/UNDO/{id}/")] {
        assert!(crate::storage::holds_undo(&path), "{path}");
        files::run(&fs, &state, FileJob::Delete, &[path], "", Reach::Anywhere);
    }
    assert!(space(name).join(id.to_string()).join("0").exists());
    let state = State::new(Settings::default());
    undo::sweep(&fs, &state, undo::limit_now(&state)).unwrap();
    assert!(undo::entries(&fs, &state).unwrap().iter().any(undo::Entry::holds_tickets));
    undone(&console, &fs, &state, id);
}

/// A card whose stat of one path fails.
struct Flaky {
    card: HostFs,
    path: String,
}

impl Fs for Flaky {
    fn stat(&self, path: &str) -> io::Result<Found> {
        if path == self.path { Err(io::ErrorKind::Other.into()) } else { self.card.stat(path) }
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Found) -> bool) -> io::Result<()> {
        self.card.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.card.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.card.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.card.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.card.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.card.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.card.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.card.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.card.space()
    }
}

#[test]
fn a_marked_entry_stays_listed_when_a_copy_does_not_stat() {
    let name = "guard-flaky";
    let (console, fs, _, id) = swept(name);
    // A lost index: the next start reads every folder's record.
    std::fs::remove_file(space(name).join("index")).unwrap();
    let flaky = Flaky { card: fs, path: format!("{}/{id}/0", crate::card::dirs::UNDO) };
    let state = State::new(Settings::default());
    undo::sweep(&flaky, &state, undo::limit_now(&state)).unwrap();
    assert!(space(name).join(id.to_string()).join("0").exists());
    let ids: Vec<u32> = undo::entries(&flaky, &state).unwrap().iter().map(|entry| entry.id).collect();
    assert_eq!(ids, [id]);
    undone(&console, &flaky.card, &state, id);
}

#[test]
fn a_marked_folder_holding_a_copy_no_record_lists_stays() {
    let name = "guard-unlisted";
    let (console, fs, _, id) = swept(name);
    let folder = space(name).join(id.to_string());
    std::fs::rename(folder.join("0"), folder.join("1")).unwrap();
    std::fs::remove_file(space(name).join("index")).unwrap();
    for _ in 0..2 {
        let state = State::new(Settings::default());
        undo::sweep(&fs, &state, undo::limit_now(&state)).unwrap();
        assert!(lines(&state).iter().any(|line| line == "KEEP 1 unreadable undo entry with ticket copies"));
    }
    assert!(folder.join("1").exists() && folder.join("tickets").exists());
    assert_eq!(console.ids(), [7]);
}
