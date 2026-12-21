//! A game with a save, a card and a log.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::faulty::Faulty;
use crate::config::Settings;
use crate::host::HostFs;
use crate::lock::LockExt;
use crate::platform::Fs;
use crate::saves::{self, Backup, Made, Options};
use crate::state::{Finished, JobEnd, Kind, State};
use crate::storage::saves::tests::{GAME, Shelf, game};
use crate::storage::saves::{Game, games};

pub(super) struct Bench {
    pub shelf: Arc<Shelf>,
    pub sd: HostFs,
    pub state: Arc<State>,
    pub game: Game,
}

/// A game with two files in its save.
pub(super) fn bench(name: &str) -> Bench {
    bench_named(name, "Skyglider: Resort")
}

/// Like `bench`, for a game called `title`.
pub(super) fn bench_named(name: &str, title: &str) -> Bench {
    let shelf = Arc::new(Shelf::new(&format!("store-{name}"), vec![game(GAME, title)]));
    shelf.fill(GAME, &[("main.sav", b"first"), ("slot/2.sav", b"second")]);
    let sd = HostFs::new(shelf.root.join("sd")).unwrap();
    let state = State::new(Settings::default());
    let game = games(&shelf.titles).remove(0);
    Bench { shelf, sd, state, game }
}

impl Bench {
    pub fn back_up(&self) -> io::Result<Backup> {
        saves::back_up(self.shelf.as_ref(), &self.sd, &self.state, &self.game)
    }

    pub fn back_up_as(&self, options: &Options) -> io::Result<Made> {
        self.back_up_on(&self.sd, options)
    }

    pub fn back_up_on(&self, sd: &dyn Fs, options: &Options) -> io::Result<Made> {
        saves::back_up_with(self.shelf.as_ref(), sd, &self.state, &self.game, options)
    }

    pub fn restore(&self, backup: &Backup) -> io::Result<Backup> {
        self.restore_on(&self.sd, backup)
    }

    pub fn restore_on(&self, sd: &dyn Fs, backup: &Backup) -> io::Result<Backup> {
        saves::restore(self.shelf.as_ref(), sd, &self.state, &self.game, backup)
    }

    /// Every name in the game's folder, hidden ones too, sorted.
    pub fn folder_names(&self) -> Vec<String> {
        let listed = std::fs::read_dir(self.on_disk(&saves::folder(&self.game))).unwrap();
        let mut names: Vec<String> =
            listed.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    /// The same card, which fails or reacts where told.
    pub fn faulty(&self) -> Faulty {
        Faulty::new(HostFs::new(self.shelf.root.join("sd")).unwrap())
    }

    pub fn on_disk(&self, path: &str) -> PathBuf {
        self.shelf.root.join("sd").join(path.trim_start_matches('/'))
    }

    /// The save played on: one file changed, one new.
    pub fn play(&self) {
        self.shelf.fill(GAME, &[("main.sav", b"later"), ("new.sav", b"new")]);
    }

    /// What the save holds now, by path.
    pub fn save(&self) -> Vec<(String, Vec<u8>)> {
        files(&self.shelf.save(GAME))
    }

    pub fn commits(&self) -> u32 {
        self.shelf.knobs.commits.load(Ordering::Relaxed)
    }

    pub fn ended(&self) -> Vec<(Kind, JobEnd)> {
        let job = |finished: Finished| match finished {
            Finished::Job(job) => Some((job.job.kind, job.end)),
            Finished::Install(_) => None,
        };
        self.state.finished().into_iter().filter_map(job).collect()
    }

    pub fn logged(&self) -> Vec<String> {
        self.state
            .with_log_since(0, |fresh| fresh.lines.map(|line| line.text(lang::Language::DEFAULT.locale())).collect())
    }

    /// Cancels every job as the archive opens the `nth` time.
    pub fn cancel_on_open(&self, nth: usize) {
        let (state, opened) = (self.state.clone(), AtomicUsize::new(0));
        let hook = move || {
            if opened.fetch_add(1, Ordering::Relaxed) + 1 == nth {
                state.cancel_all();
            }
        };
        *self.shelf.knobs.on_open.locked() = Some(Box::new(hook));
    }
}

/// Every file below `root`, by its path there, sorted.
pub(super) fn files(root: &Path) -> Vec<(String, Vec<u8>)> {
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

pub(super) fn first_save() -> Vec<(String, Vec<u8>)> {
    vec![("main.sav".into(), b"first".to_vec()), ("slot/2.sav".into(), b"second".to_vec())]
}

pub(super) fn played_save() -> Vec<(String, Vec<u8>)> {
    let played = [("main.sav", &b"later"[..]), ("new.sav", b"new"), ("slot/2.sav", b"second")];
    played.iter().map(|(name, bytes)| (name.to_string(), bytes.to_vec())).collect()
}
