//! A console in memory for the list's tests.

use std::collections::HashMap;
use std::io;
use std::sync::{Arc, Mutex};

use super::{Details, TitleSource};
use crate::lock::LockExt;
use crate::platform::{FileRead, Fs, Media, Named, Stage};
use crate::storage::memory_file;
use crate::titles::kept::{Build, ICON_PIXELS};

pub const GAME: u64 = 0x0004_0000_0012_6300;
pub const OTHER: u64 = 0x0004_0000_0005_5D00;
pub const UPDATE: u64 = 0x0004_000E_0012_6300;
pub const SYSTEM: u64 = 0x0004_0010_0002_1800;

/// Runs once, in the middle of one title's reading.
pub type During = Box<dyn FnOnce() + Send>;

/// What the title manager lists, and files that always answer.
#[derive(Default)]
pub struct Console {
    pub builds: Mutex<Vec<Build>>,
    /// Every reading taken, in order.
    pub reads: Mutex<Vec<(u64, Stage)>>,
    /// Runs while this title's names are read.
    pub during: Mutex<Option<(u64, During)>>,
    /// Every list asked for, in order.
    pub listed: Mutex<Vec<Media>>,
    /// Media whose titles will not list.
    pub failing: Mutex<Vec<Media>>,
    /// Titles that will not read alone.
    pub unread: Mutex<Vec<u64>>,
    /// Icon files that will not open.
    pub unreadable: Mutex<Vec<u64>>,
    /// Bumped on each install, so names tell builds apart.
    pub edition: Mutex<u32>,
    /// RomFS images by title; others have none.
    pub romfs: Mutex<HashMap<u64, Vec<u8>>>,
    /// Titles whose RomFS was opened, in order.
    pub romfs_opened: Mutex<Vec<u64>>,
    /// The CTR NAND of a European console.
    pub ctr_nand: Mutex<Option<Arc<dyn Fs>>>,
    pub ctr_nand_opened: Mutex<u32>,
    /// Runs as the CTR NAND is opened.
    pub during_nand: Mutex<Option<During>>,
    pub twl_nand: Mutex<Option<Arc<dyn Fs>>>,
    pub twl_nand_opened: Mutex<u32>,
}

pub fn build(id: u64, media: Media, version: u16) -> Build {
    Build { id, media, version, size: 1 << 20 }
}

/// A game, its update and a system app.
pub fn console() -> Arc<Console> {
    let console = Console::default();
    *console.builds.locked() =
        vec![build(GAME, Media::Sd, 0), build(UPDATE, Media::Sd, 1040), build(SYSTEM, Media::Nand, 7)];
    Arc::new(console)
}

impl Console {
    /// The name a reading of `id` gives now.
    pub fn name(&self, id: u64) -> String {
        format!("{id:X} {}", self.edition.locked())
    }

    pub fn reads_of(&self, stage: Stage) -> Vec<u64> {
        self.reads.locked().iter().filter(|(_, read)| *read == stage).map(|(id, _)| *id).collect()
    }

    /// Installs `build`, as a new edition.
    pub fn install(&self, build: Build) {
        *self.edition.locked() += 1;
        let mut builds = self.builds.locked();
        builds.retain(|known| (known.id, known.media) != (build.id, build.media));
        builds.push(build);
    }

    pub fn remove(&self, id: u64) {
        self.builds.locked().retain(|known| known.id != id);
    }
}

impl TitleSource for Console {
    fn builds(&self, media: Media) -> io::Result<Vec<Build>> {
        self.listed.locked().push(media);
        if self.failing.locked().contains(&media) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(self.builds.locked().iter().copied().filter(|build| build.media == media).collect())
    }

    fn build(&self, id: u64, media: Media) -> io::Result<Option<Build>> {
        if self.unread.locked().contains(&id) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(self.builds.locked().iter().copied().find(|build| (build.id, build.media) == (id, media)))
    }

    fn named(&self, build: &Build) -> io::Result<Named> {
        self.reads.locked().push((build.id, Stage::Named));
        let name = self.name(build.id);
        let during = self.during.locked().take_if(|(id, _)| *id == build.id);
        if let Some((_, during)) = during {
            during();
        }
        if self.unreadable.locked().contains(&build.id) {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(Named { name, small: vec![1; ICON_PIXELS].into(), region: 2, ..Named::default() })
    }

    fn details(&self, build: &Build) -> Details {
        self.reads.locked().push((build.id, Stage::Detailed));
        Details { product: format!("CTR-P-{:04X}", build.id & 0xFFFF), items: None }
    }

    fn romfs(&self, build: &Build) -> io::Result<Box<dyn FileRead>> {
        self.romfs_opened.locked().push(build.id);
        let image = self.romfs.locked().get(&build.id).cloned();
        image.map(memory_file).ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn region(&self) -> Option<u8> {
        Some(2)
    }

    fn ctr_nand(&self) -> io::Result<Arc<dyn Fs>> {
        *self.ctr_nand_opened.locked() += 1;
        if let Some(during) = self.during_nand.locked().take() {
            during();
        }
        self.ctr_nand.locked().clone().ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn twl_nand(&self) -> io::Result<Arc<dyn Fs>> {
        *self.twl_nand_opened.locked() += 1;
        self.twl_nand.locked().clone().ok_or_else(|| io::ErrorKind::NotFound.into())
    }
}
