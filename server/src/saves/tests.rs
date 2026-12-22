//! Backups and restores against save archives in host folders.

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::config::Settings;
use crate::failure::Failure;
use crate::host::HostFs;
use crate::lock::LockExt;
use crate::state::{Finished, JobEnd, State};
use crate::storage::saves::games;
use crate::storage::saves::tests::{GAME, Shelf, game};

/// A game with a save, an SD card, the log.
struct Bench {
    shelf: Arc<Shelf>,
    sd: HostFs,
    state: Arc<State>,
    game: Game,
}

fn bench(name: &str) -> Bench {
    let shelf = Arc::new(Shelf::new(name, vec![game(GAME, "Skyglider: Resort")]));
    shelf.fill(GAME, &[("main.sav", b"first"), ("slot/2.sav", b"second")]);
    let sd = HostFs::new(shelf.root.join("sd")).unwrap();
    let state = State::new(Settings::default());
    let game = games(&shelf.titles).remove(0);
    Bench { shelf, sd, state, game }
}

impl Bench {
    fn back_up(&self) -> io::Result<Backup> {
        back_up(self.shelf.as_ref(), &self.sd, &self.state, &self.game)
    }

    fn restore(&self, backup: &Backup) -> io::Result<Backup> {
        restore(self.shelf.as_ref(), &self.sd, &self.state, &self.game, backup)
    }

    /// The save played on: one file changed, one new.
    fn play(&self) {
        self.shelf.fill(GAME, &[("main.sav", b"later"), ("new.sav", b"new")]);
    }

    fn save(&self) -> Vec<(String, Vec<u8>)> {
        files(&self.shelf.save(GAME))
    }

    fn on_disk(&self, path: &str) -> std::path::PathBuf {
        self.shelf.root.join("sd").join(path.trim_start_matches('/'))
    }

    fn ended(&self) -> Vec<(Kind, JobEnd)> {
        let job = |finished: Finished| match finished {
            Finished::Job(job) => Some((job.job.kind, job.end)),
            Finished::Install(_) => None,
        };
        self.state.finished().into_iter().filter_map(job).collect()
    }

    fn logged(&self) -> Vec<String> {
        self.state
            .with_log_since(0, |fresh| fresh.lines.map(|line| line.text(lang::Language::DEFAULT.locale())).collect())
    }

    /// Cancels every job as the archive opens the `nth` time.
    fn cancel_on_open(&self, nth: usize) {
        let (state, opened) = (self.state.clone(), AtomicUsize::new(0));
        let hook = move || {
            if opened.fetch_add(1, Ordering::Relaxed) + 1 == nth {
                state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
            }
        };
        *self.shelf.knobs.on_open.locked() = Some(Box::new(hook));
    }
}

/// Every file below `root`, by its path there, sorted.
fn files(root: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, dir: &Path, found: &mut Vec<(String, Vec<u8>)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, found);
            } else {
                let name = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                found.push((name, std::fs::read(&path).unwrap()));
            }
        }
    }
    let mut found = Vec::new();
    walk(root, root, &mut found);
    found.sort();
    found
}

fn first_save() -> Vec<(String, Vec<u8>)> {
    vec![("main.sav".into(), b"first".to_vec()), ("slot/2.sav".into(), b"second".to_vec())]
}

fn played_save() -> Vec<(String, Vec<u8>)> {
    let played = [("main.sav", &b"later"[..]), ("new.sav", b"new"), ("slot/2.sav", b"second")];
    played.iter().map(|(name, bytes)| (name.to_string(), bytes.to_vec())).collect()
}

#[test]
fn a_backup_lands_whole_in_a_folder_named_by_its_time() {
    let bench = bench("backup");
    let made = bench.back_up().unwrap();
    let folder = folder(&bench.game);
    assert_eq!(paths::parent(&made.path), folder);
    assert_eq!(time::parse_file_stamp(made.name()), Some(made.made));
    assert_eq!(files(&bench.on_disk(&format!("{}/save", made.path))), first_save());
    assert_eq!(made.bytes, 11);
    let names: Vec<String> = crate::card::listed(&bench.sd, &folder).into_iter().map(|entry| entry.name).collect();
    assert_eq!(names, [made.name()]);
    assert_eq!(bench.ended(), [(Kind::Backup, JobEnd::Done)]);
    assert!(bench.logged().iter().any(|line| line == "BACKUP Skyglider: Resort 11B"), "{:?}", bench.logged());
    assert_eq!(bench.save(), first_save());
    assert_eq!(bench.shelf.knobs.commits.load(Ordering::Relaxed), 0);
    assert_eq!(backups(&bench.sd, &bench.game), [made]);
}

#[test]
fn a_cancelled_backup_leaves_nothing_behind() {
    let bench = bench("backup-cancel");
    bench.cancel_on_open(1);
    assert!(bench.back_up().is_err());
    let folder = bench.on_disk(&folder(&bench.game));
    assert!(std::fs::read_dir(&folder).unwrap().next().is_none(), "{folder:?}");
    assert_eq!(bench.ended(), [(Kind::Backup, JobEnd::Cancelled)]);
    assert!(bench.logged().iter().any(|line| line.ends_with("cancelled, nothing kept")));
    assert!(backups(&bench.sd, &bench.game).is_empty() && bench.save() == first_save());
}

#[test]
fn backups_list_newest_first_and_skip_other_names() {
    let bench = bench("backups-list");
    let folder = folder(&bench.game);
    for name in ["20261128-101500", "20261129-080000", "20261129-080000-2", ".20261129-090000", "notes", "2026"] {
        std::fs::create_dir_all(bench.on_disk(&paths::join(&folder, name))).unwrap();
    }
    std::fs::write(bench.on_disk(&format!("{folder}/20261128-101500/a.sav")), [0; 30]).unwrap();
    let found: Vec<(String, u64)> =
        backups(&bench.sd, &bench.game).iter().map(|backup| (backup.name().to_string(), backup.bytes)).collect();
    let names = [("20261129-080000-2", 0), ("20261129-080000", 0), ("20261128-101500", 30)];
    assert_eq!(found, names.map(|(name, bytes)| (name.to_string(), bytes)));
    assert_eq!(
        free_name(&bench.sd, &folder, time::parse_file_stamp("20261129-080000").unwrap()).unwrap(),
        "20261129-080000-3"
    );
    bench.back_up().unwrap();
    assert!(!bench.on_disk(&format!("{folder}/.20261129-090000")).exists());
}

#[test]
fn a_restore_keeps_the_save_writes_the_backup_and_clears_the_secure_value() {
    let bench = bench("restore");
    let old = bench.back_up().unwrap();
    bench.play();
    bench.shelf.knobs.secure.locked().push(GAME);
    let kept = bench.restore(&old).unwrap();
    assert_eq!(bench.save(), first_save());
    assert_eq!(files(&bench.on_disk(&format!("{}/save", kept.path))), played_save());
    assert_eq!(bench.shelf.knobs.commits.load(Ordering::Relaxed), 1);
    assert!(bench.shelf.knobs.secure.locked().is_empty());
    assert_eq!(bench.ended(), [(Kind::Backup, JobEnd::Done), (Kind::Restore, JobEnd::Done)]);
    let logged = bench.logged();
    let restored = format!("RESTORE Skyglider: Resort from {}", old.name());
    assert!(logged.contains(&restored) && logged.iter().any(|line| line == "DELETE secure value of Skyglider: Resort"));
    // The copy made first undoes the restore.
    assert_eq!(backups(&bench.sd, &bench.game).first(), Some(&kept));
    bench.restore(&kept).unwrap();
    assert_eq!(bench.save(), played_save());
}

#[test]
fn a_failed_write_puts_the_save_back() {
    let bench = bench("restore-fails");
    let old = bench.back_up().unwrap();
    bench.play();
    *bench.shelf.knobs.creates_left.locked() = Some(1);
    assert!(bench.restore(&old).is_err());
    assert_eq!(bench.save(), played_save());
    assert_eq!(bench.shelf.knobs.commits.load(Ordering::Relaxed), 1);
    assert!(matches!(bench.ended().last(), Some((Kind::Restore, JobEnd::Failed(_)))));
    let logged = bench.logged();
    assert!(logged.iter().any(|line| line.starts_with("RESTORE Skyglider: Resort: ")), "{logged:?}");
    assert!(logged.iter().any(|line| line == "RESTORE Skyglider: Resort: old save put back"), "{logged:?}");
}

#[test]
fn a_secure_value_left_set_puts_the_save_back() {
    let bench = bench("restore-secure");
    let old = bench.back_up().unwrap();
    bench.play();
    bench.shelf.knobs.secure.locked().push(GAME);
    bench.shelf.knobs.fails_secure.store(true, Ordering::Relaxed);
    assert!(bench.restore(&old).is_err());
    assert_eq!(bench.save(), played_save());
    assert_eq!(bench.shelf.knobs.commits.load(Ordering::Relaxed), 2);
    assert_eq!(*bench.shelf.knobs.secure.locked(), [GAME]);
}

#[test]
fn a_cancelled_restore_puts_the_save_back_and_says_so() {
    let bench = bench("restore-cancel");
    let old = bench.back_up().unwrap();
    bench.play();
    // The first opening keeps the save; the second writes it.
    bench.cancel_on_open(2);
    assert!(bench.restore(&old).is_err());
    assert_eq!(bench.save(), played_save());
    assert!(matches!(bench.ended().last(), Some((Kind::Restore, JobEnd::Cancelled))));
    let logged = bench.logged();
    assert!(logged.iter().any(|line| line == "RESTORE Skyglider: Resort: cancelled"), "{logged:?}");
    assert!(logged.iter().any(|line| line == "RESTORE Skyglider: Resort: old save put back"), "{logged:?}");
}

#[test]
fn a_failed_put_back_names_the_copy_kept() {
    let bench = bench("restore-stuck");
    let old = bench.back_up().unwrap();
    bench.play();
    bench.shelf.knobs.fails_commit.store(true, Ordering::Relaxed);
    assert!(bench.restore(&old).is_err());
    let kept = backups(&bench.sd, &bench.game).remove(0);
    assert_eq!(files(&bench.on_disk(&format!("{}/save", kept.path))), played_save());
    let put_back = format!("RESTORE Skyglider: Resort not put back, old save in {}: ", kept.path);
    assert!(bench.logged().iter().any(|line| line.starts_with(&put_back)), "{:?}", bench.logged());
}

#[test]
fn a_restore_over_a_save_that_does_not_open_says_so_and_writes_nothing() {
    let bench = bench("restore-unreadable");
    let old = bench.back_up().unwrap();
    std::fs::remove_dir_all(bench.shelf.save(GAME)).unwrap();
    let error = bench.restore(&old).unwrap_err();
    assert_eq!(Failure::of_io(&error), Failure::SaveUnreadable);
    let ended = bench.ended();
    let Some((Kind::Restore, JobEnd::Failed(fault))) = ended.last() else { panic!("{ended:?}") };
    let (line, logged) = (fault.line(lang::Language::DEFAULT), bench.logged());
    let advice = "save unreadable, the game must make a new one, start the game once, then restore again";
    assert!(line.starts_with(advice), "{line}");
    let said = "RESTORE Skyglider: Resort: save unreadable, the game must make a new one";
    assert!(logged.iter().any(|line| line.starts_with(said)), "{logged:?}");
    assert!(!bench.shelf.save(GAME).exists());
    assert_eq!(bench.shelf.knobs.commits.load(Ordering::Relaxed), 0);
    assert_eq!(backups(&bench.sd, &bench.game), [old]);
}

#[test]
fn a_restore_that_cannot_keep_the_save_writes_nothing() {
    let bench = bench("restore-unkept");
    let old = bench.back_up().unwrap();
    bench.play();
    bench.cancel_on_open(1);
    assert!(bench.restore(&old).is_err());
    assert_eq!(bench.save(), played_save());
    assert_eq!(bench.shelf.knobs.commits.load(Ordering::Relaxed), 0);
    assert!(!bench.logged().iter().any(|line| line.contains("put back")));
    assert_eq!(backups(&bench.sd, &bench.game), [old]);
}
