//! The kept homebrew table and its files on the card.

use std::sync::Arc;

use super::found::{self, Installed, Placed, Shared};
use super::rows::Row;
use crate::homebrew::Releases;
use crate::homebrew::news::News;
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
    /// The apps the newest tables brought or changed.
    pub news: News,
    /// The apps' files that no Titles row shows.
    pub placed: Placed,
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
        let placed = Placed::read(fs, &releases.releases, &shared, job);
        KeptTable { news: News::read(fs, now), placed, releases, shared, stamp }
    }

    /// The table's apps on the console, from `rows` and files.
    pub fn installed(&self, rows: &[Row]) -> Vec<Installed> {
        found::found(&self.placed, rows, &self.releases.releases, &self.shared)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::config::Settings;
    use crate::homebrew::Release;
    use crate::homebrew::news::Mark;
    use crate::homebrew::tests::{app, published};
    use crate::host::HostFs;
    use crate::state::{Kind, Reach, State};
    use crate::storage::NEWS_FILE;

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
        assert!(table.releases.releases.is_empty() && table.installed(&[]).is_empty());
    }

    #[test]
    fn an_unchanged_table_is_shared_and_its_files_are_looked_for_again() {
        let (root, fs) = card("shared");
        let relay = Release { files: vec!["%NDS%/relay.nds".into()], ..app("Relay", "v1", "") };
        let write = |path: &str, text: &str| std::fs::write(root.join(&path[1..]), text).unwrap();
        write(RELEASES_FILE, &published(&[relay]));
        let first = read(&fs, &KeptTable::default());
        assert!(first.installed(&[]).is_empty() && first.news.mark("Relay").is_none());
        write("/relay.nds", "");
        write(NEWS_FILE, "name\tseen\tmark\nRelay\t90\tnew\n");
        let second = read(&fs, &first);
        assert!(Arc::ptr_eq(&first.releases, &second.releases), "the table is held once");
        assert!(Arc::ptr_eq(&first.shared, &second.shared), "what rows share is counted once");
        assert_eq!((second.installed(&[]).len(), second.news.mark("Relay")), (1, Some(Mark::New)));
        write(RELEASES_FILE, &published(&[app("Relay", "v1", ""), app("Paddle", "v1", "")]));
        assert_eq!(read(&fs, &second).releases.releases.len(), 2);
    }
}
