//! What a title source tells, stage by stage.

use std::io;
use std::sync::Arc;

use super::super::kept::Build;
use crate::platform::{FileRead, Fs, Items, Media, Named, Probed, Stage};

/// What the console tells of its titles, stage by stage.
pub trait TitleSource {
    /// The titles on `media`, from the title manager alone.
    fn builds(&self, media: Media) -> io::Result<Vec<Build>>;
    /// One title as installed now; none once it is gone.
    fn build(&self, id: u64, media: Media) -> io::Result<Option<Build>>;
    /// Its icon file's names and small icon.
    fn named(&self, build: &Build) -> io::Result<Named>;
    /// Its product code and, for DLC, its items.
    fn details(&self, build: &Build) -> Details;
    /// Its RomFS, decrypted by the system.
    fn romfs(&self, _build: &Build) -> io::Result<Box<dyn FileRead>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// The console's region, by number.
    fn region(&self) -> Option<u8> {
        None
    }
    /// The CTR NAND, for HOME Menu's icons, with debug on.
    fn ctr_nand(&self) -> io::Result<Arc<dyn Fs>> {
        Err(io::ErrorKind::Unsupported.into())
    }
    /// The TWL NAND, opened for one run of readings.
    fn twl_nand(&self) -> io::Result<Arc<dyn Fs>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// What the title manager tells besides a build.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    pub product: String,
    pub items: Option<Items>,
}

/// One reading for the reader to take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Task {
    pub build: Build,
    /// The stage its reading brings the row to.
    pub stage: Stage,
    /// Its row's turn when handed out; newer ones drop it.
    pub(super) turn: u32,
}

/// What a reading found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// The icon file's part; none when unreadable.
    Named(Option<Named>),
    Details {
        details: Details,
        installed: Option<u64>,
        /// What a forwarder or icon starts.
        starts: Option<Probed>,
    },
}

/// What a first listing found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Listed {
    pub titles: usize,
    /// Rows read whole from kept readings.
    pub kept: usize,
}
