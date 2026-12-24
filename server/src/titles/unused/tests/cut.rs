//! Power cuts while tickets are kept; unreadable records.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;
use crate::files::{self, Job as FileJob};
use crate::platform::{Entry as Found, FileRead, FileWrite, Fs, Space};
use crate::state::Reach;
use crate::undo;

/// A card dying at a rename: later writes fail too.
struct Cut {
    card: HostFs,
    renames_left: AtomicUsize,
    is_dead: AtomicBool,
}

impl Cut {
    fn alive(&self) -> io::Result<()> {
        if self.is_dead.load(Ordering::Relaxed) { Err(io::ErrorKind::BrokenPipe.into()) } else { Ok(()) }
    }
}

impl Fs for Cut {
    fn stat(&self, path: &str) -> io::Result<Found> {
        self.card.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Found) -> bool) -> io::Result<()> {
        self.card.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.card.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.alive()?;
        self.card.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.alive()?;
        self.card.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.alive()?;
        self.card.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.alive()?;
        self.card.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.alive()?;
        self.card.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.alive()?;
        if self.renames_left.try_update(Ordering::Relaxed, Ordering::Relaxed, |left| left.checked_sub(1)).is_err() {
            self.is_dead.store(true, Ordering::Relaxed);
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        self.card.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.card.space()
    }
}

/// A card whose ticket copies land with one byte changed.
struct Garbling(HostFs);

struct Garbled(Box<dyn FileWrite>);

impl FileWrite for Garbled {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        let mut changed = buffer.to_vec();
        if let Some(last) = changed.last_mut() {
            *last ^= 0xFF;
        }
        self.0.write(&changed)
    }
    fn finish(self: Box<Self>) -> io::Result<()> {
        self.0.finish()
    }
}

impl Fs for Garbling {
    fn stat(&self, path: &str) -> io::Result<Found> {
        self.0.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Found) -> bool) -> io::Result<()> {
        self.0.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.0.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let file = self.0.create(path, size)?;
        let is_own = ["info", "index", "tickets"].iter().any(|own| path.contains(own));
        Ok(if crate::storage::is_undo(path) && !is_own { Box::new(Garbled(file)) } else { file })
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
        self.0.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.0.space()
    }
}

#[test]
fn a_copy_that_reads_back_different_stops_its_delete() {
    let console = Console::with(&[], &[(BOUGHT, 6, OWN)]);
    let (fs, state) = card("cut-garble", &Settings::default());
    let removed = remove(&console, &Garbling(fs), &state, &[tied(BOUGHT, 6, OWN)]).unwrap();
    assert_eq!((removed.failed, removed.removed, console.ids()), (1, 0, vec![6]));
}

/// One title's two tickets; choosing one rewrites the record.
fn console() -> Console {
    Console::with(&[], &[(BOUGHT, 6, OWN), (BOUGHT, 7, OWN)])
}

/// The space's folder on the card `name`.
fn space(name: &str) -> PathBuf {
    root(name).join(&crate::card::dirs::UNDO[1..])
}

/// The next start: the space tidied, every ticket entry undone.
fn restart_and_undo(fs: &HostFs, console: &Console) -> Arc<State> {
    let state = State::new(Settings::default());
    undo::sweep(fs, &state, undo::limit_now(&state)).unwrap();
    for entry in undo::entries(fs, &state).unwrap().iter().filter(|entry| entry.holds_tickets()) {
        undo::restore_job(fs, &state, console, entry.id, None).unwrap();
    }
    state
}

#[test]
fn a_power_cut_at_any_rename_leaves_each_ticket_on_the_console_or_kept() {
    for renames in 0.. {
        let console = console();
        let (card, state) = card("cut-each", &Settings::default());
        let cut = Cut { card, renames_left: AtomicUsize::new(renames), is_dead: AtomicBool::new(false) };
        let _ = remove(&console, &cut, &state, &[tied(BOUGHT, 6, OWN)]);
        restart_and_undo(&cut.card, &console);
        assert_eq!(console.ids(), [6, 7], "cut at rename {renames}");
        if !cut.is_dead.into_inner() {
            break;
        }
    }
}

#[test]
fn a_power_cut_inside_the_records_rewrite_keeps_the_ticket_copies() {
    for part in ["info.kgb-part", "info.part"] {
        cut_rewrite(part);
    }
}

/// The new record is whole in `part`, the old aside.
fn cut_rewrite(part: &str) {
    let name = "cut-rewrite";
    let console = console();
    let (fs, state) = card(name, &Settings::default());
    remove(&console, &fs, &state, &[tied(BOUGHT, 6, OWN)]).unwrap();
    assert_eq!(console.ids(), [7]);
    // A cut's leftovers: no index line, record aside, part file.
    let id = undo::entries(&fs, &state).unwrap()[0].id;
    std::fs::write(space(name).join("index"), format!("{} undo 1\t{}\n", lang::app_id!(), id + 1)).unwrap();
    let folder = space(name).join(id.to_string());
    let aside = folder.join(format!(".info.{}-old", lang::app_id!()));
    std::fs::rename(folder.join("info"), &aside).unwrap();
    // Only the new record says what to give back.
    std::fs::copy(&aside, folder.join(part)).unwrap();
    restart_and_undo(&fs, &console);
    assert_eq!(console.ids(), [6, 7]);
}

#[test]
fn a_files_delete_inside_the_undo_space_is_refused_and_undo_still_works() {
    let name = "cut-files";
    let console = console();
    let (fs, state) = card(name, &Settings::default());
    remove(&console, &fs, &state, &[tied(BOUGHT, 6, OWN)]).unwrap();
    let id = undo::entries(&fs, &state).unwrap()[0].id;
    let folder = format!("{}/{id}", crate::card::dirs::UNDO);
    for path in [folder.as_str(), "/3ds/kgb"] {
        files::run(&fs, &state, FileJob::Delete, &[path.to_string()], "", Reach::Anywhere);
    }
    assert!(lines(&state).iter().any(|line| line == &format!("DELETE {id}: kept for undo only")));
    undo::restore_job(&fs, &state, &console, id, None).unwrap();
    assert_eq!(console.ids(), [6, 7]);
}

#[test]
fn a_folder_marked_for_tickets_stays_without_its_record_and_others_go() {
    let name = "cut-damaged";
    let console = console();
    let (fs, state) = card(name, &Settings::default());
    remove(&console, &fs, &state, &[tied(BOUGHT, 6, OWN)]).unwrap();
    std::fs::write(root(name).join("note.txt"), b"mine").unwrap();
    files::run(&fs, &state, FileJob::Delete, &["/note.txt".to_string()], "", Reach::Anywhere);
    let ids: Vec<u32> = undo::entries(&fs, &state).unwrap().iter().map(|entry| entry.id).collect();
    for id in &ids {
        std::fs::write(space(name).join(id.to_string()).join("info"), b"not a record").unwrap();
    }
    std::fs::remove_file(space(name).join("index")).unwrap();
    for _ in 0..2 {
        let state = restart_and_undo(&fs, &console);
        assert!(lines(&state).iter().any(|line| line == "KEEP 1 unreadable undo entry with ticket copies"));
    }
    let [tickets, note] = ids.as_slice() else { panic!("two entries: {ids:?}") };
    assert!(space(name).join(tickets.to_string()).join("0").exists());
    assert!(!space(name).join(note.to_string()).exists());
    assert_eq!(console.ids(), [7]);
}
