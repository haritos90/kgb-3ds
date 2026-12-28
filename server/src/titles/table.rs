//! The kept homebrew table and its files on the card.

use std::sync::Arc;

use super::found::{self, Installed, Look, Placed, Proof, Shared};
use super::launcher::Launcher;
use super::ready::Programs;
use super::rows::Row;
use crate::homebrew::Releases;
use crate::platform::Fs;
use crate::state::Transfer;
use crate::storage::RELEASES_FILE;

/// A file's size and time, to tell when it changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    size: u64,
    /// Seconds since 1970.
    written: Option<u64>,
}

/// One reading of the card, shared by the screens.
#[derive(Clone, Debug, Default)]
pub struct KeptTable {
    /// Empty before any homebrew check.
    pub releases: Arc<Releases>,
    /// What several of its rows name.
    shared: Arc<Shared>,
    /// When the card was read, in seconds since 1970.
    pub read_at: u64,
    /// The apps' files that no Titles row shows.
    pub placed: Placed,
    /// The homebrew launcher, when it is one the table lists.
    launcher: Option<Launcher>,
    /// What DS-type titles start from the card.
    pub programs: Programs,
    stamp: Option<Stamp>,
}

impl KeptTable {
    /// Reads the card as `job`, reusing an unchanged `known` table.
    pub fn read(fs: &dyn Fs, known: &KeptTable, now: u64, job: &Transfer) -> KeptTable {
        let stamp = fs.stat(RELEASES_FILE).ok().map(|entry| Stamp { size: entry.size, written: entry.mtime });
        let is_known = stamp.is_some() && stamp == known.stamp;
        let (releases, shared) = if is_known {
            (known.releases.clone(), known.shared.clone())
        } else {
            let releases = Releases::kept(fs);
            let shared = Shared::of(&releases.releases);
            (Arc::new(releases), Arc::new(shared))
        };
        let launcher = Launcher::read(fs, known.launcher.as_ref());
        let placed = Placed::read(fs, &releases.releases, &shared, launcher.as_ref(), job);
        KeptTable { read_at: now, placed, releases, shared, launcher, programs: Programs::read(fs), stamp }
    }

    /// The table's apps beside `rows` and its files.
    pub fn look<'a>(&'a self, rows: &'a [Row]) -> Look<'a> {
        Look { placed: &self.placed, rows, releases: &self.releases.releases }
    }

    /// The table's apps on the console, from free proofs.
    pub fn installed(&self, rows: &[Row], is_free: &dyn Fn(usize, &Proof) -> bool) -> Vec<Installed> {
        found::found(&self.placed, rows, &self.releases.releases, &self.shared, is_free)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::path::PathBuf;
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;
    use crate::config::Settings;
    use crate::homebrew::Release;
    use crate::homebrew::tests::{app, published};
    use crate::host::HostFs;
    use crate::state::{Kind, Reach, State};
    use crate::titles::homebrew::tests::program_by;

    fn card(name: &str) -> (PathBuf, HostFs) {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/kept-table-unit").join(name);
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
        (root.clone(), HostFs::new(&root).unwrap())
    }

    fn read(fs: &HostFs, known: &KeptTable) -> KeptTable {
        let state = State::new(Settings::default());
        let job = state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere);
        KeptTable::read(fs, known, 100, &job.transfer)
    }

    #[test]
    fn a_card_without_a_table_reads_empty() {
        let (_, fs) = card("empty");
        let table = read(&fs, &KeptTable::default());
        assert!(table.releases.releases.is_empty() && table.installed(&[], &|_, _| true).is_empty());
    }

    #[test]
    fn an_unchanged_table_is_shared_and_its_files_are_looked_for_again() {
        let (root, fs) = card("shared");
        let relay = Release { files: vec!["%NDS%/relay.nds".into()], ..app("Relay", "v1", "") };
        let write = |path: &str, text: &str| std::fs::write(root.join(&path[1..]), text).unwrap();
        write(RELEASES_FILE, &published(&[relay]));
        let first = read(&fs, &KeptTable::default());
        assert!(first.installed(&[], &|_, _| true).is_empty());
        write("/relay.nds", "");
        let second = read(&fs, &first);
        assert!(Arc::ptr_eq(&first.releases, &second.releases), "the table is held once");
        assert!(Arc::ptr_eq(&first.shared, &second.shared), "what rows share is counted once");
        assert_eq!((second.installed(&[], &|_, _| true).len(), second.read_at), (1, 100));
        write(RELEASES_FILE, &published(&[app("Relay", "v1", ""), app("Paddle", "v1", "")]));
        assert_eq!(read(&fs, &second).releases.releases.len(), 2);
    }

    #[test]
    fn the_launcher_is_told_and_kept_while_its_file_is_the_same() {
        let (root, fs) = card("launcher");
        let menu = Release { files: vec!["/boot.3dsx".into()], ..app("3ds-hbmenu", "v2", "") };
        std::fs::write(root.join(&RELEASES_FILE[1..]), published(&[menu])).unwrap();
        let put = |title: &str| {
            let file = std::fs::File::create(root.join("boot.3dsx")).unwrap();
            (&file).write_all(&program_by("", title, 0)).unwrap();
            file.set_modified(UNIX_EPOCH + Duration::from_hours(1)).unwrap();
        };
        let version = |table: &KeptTable| table.installed(&[], &|_, _| true)[0].version.clone();
        put("Homebrew Menu v1");
        let first = read(&fs, &KeptTable::default());
        assert_eq!(version(&first).as_deref(), Some("v1"));
        put("Homebrew Menu v2");
        assert_eq!(version(&read(&fs, &first)).as_deref(), Some("v1"), "not read again");
        assert_eq!(version(&read(&fs, &KeptTable::default())).as_deref(), Some("v2"));
    }
}
