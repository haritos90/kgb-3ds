//! What a script's packages raised stays in its one row.

use super::*;
use crate::install::errand::{Errand, Turn};

/// Installs each path in turn, then ends as told.
struct Each(Vec<&'static str>, bool);

impl Errand for Each {
    fn run(self: Box<Self>, turn: &mut Turn<'_>) -> crate::failure::Result<()> {
        for path in self.0 {
            turn.install(path, path)?;
        }
        if self.1 { Ok(()) } else { Err(Failure::NotFound.into()) }
    }
}

const OTHER: u64 = GAME + 0x100;

/// Downgrades whose saves cannot go back, and a fresh install.
fn after(test: &str, paths: Vec<&'static str>, is_ok: bool) -> (Rig, FinishedInstall) {
    let rig = Rig::new(test, None);
    for title in [GAME, OTHER] {
        seed_sd_title(&rig, title, V2, Some(("slot.bin", b"precious")));
    }
    rig.system.fail_format_save.store(true, Ordering::Release);
    fs::write(rig.sd_path("/old.cia"), cia_version(GAME, V1)).unwrap();
    fs::write(rig.sd_path("/older.cia"), cia_version(OTHER, V1)).unwrap();
    fs::write(rig.sd_path("/next.cia"), cia_version(GAME + 0x200, V1)).unwrap();
    rig.installer.queue_errand("Sample", Box::new(Each(paths, is_ok))).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while rig.state.finished_installs().is_empty() || !rig.installer.is_idle() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let row = rig.last_install();
    (rig, row)
}

fn warned(row: &FinishedInstall) -> (Option<Failure>, SaveNote) {
    (row.warning.as_ref().map(|fault| fault.failure), row.save)
}

#[test]
fn a_save_not_restored_is_told_whatever_installs_after_it() {
    let (rig, row) = after("errand-two", vec!["/old.cia", "/next.cia"], true);
    assert_eq!(warned(&row), (Some(Failure::SaveNotRestored), SaveNote::BackupKept));
    assert_eq!((row.outcome(), row.failure), (Outcome::Warning, None));
    let path = row.save_backup.expect("the backup's folder");
    assert_eq!(backup_file(&rig, &path, "slot.bin"), b"precious");
    assert!(rig.logged().iter().any(|line| line.contains("Sample") && line.contains(&path)));
}

#[test]
fn a_save_not_restored_is_told_after_a_later_failure() {
    let (rig, row) = after("errand-fails", vec!["/old.cia"], false);
    assert_eq!(warned(&row), (Some(Failure::SaveNotRestored), SaveNote::BackupKept));
    assert_eq!(row.failure.map(|fault| fault.failure), Some(Failure::NotFound));
    let path = row.save_backup.expect("the backup's folder");
    assert_eq!(backup_file(&rig, &path, "slot.bin"), b"precious");
    // A failed row's line leaves warnings to their own.
    let own = "INSTALL /old.cia save not restored";
    let is_logged = |line: &&String| line.contains(": save data not restored") && !line.contains(own);
    assert_eq!(rig.logged().iter().filter(is_logged).count(), 1, "{:?}", rig.logged());
}

#[test]
fn each_save_not_restored_is_named() {
    let (_, row) = after("errand-saves", vec!["/old.cia", "/older.cia"], true);
    let told = row.warning.and_then(|fault| fault.detail).expect("the folders");
    let folders: Vec<&str> = told.split(", ").collect();
    assert_eq!((folders.len(), Some(folders[0])), (2, row.save_backup.as_deref()));
    assert_ne!(folders[0], folders[1]);
}
