//! The selected row's large icon, read in the background.

use std::sync::Arc;

use server::platform::{Fs, Media};
use server::roms;
use server::titles::homebrew;
use ui::model::Icon;

use crate::app::App;
use crate::nav::lane::Lane;

/// Where a large icon is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A `.3dsx` file's icon file.
    File(String),
    /// An installed title's icon file or DS banner.
    Title(u64, Media),
    /// A DS game file's banner.
    Rom(String),
}

/// One source's icon; none when it has none.
struct Read {
    source: Source,
    icon: Option<Icon>,
}

#[derive(Default)]
pub struct LargeIcon {
    lane: Lane<Read>,
    last: Option<Read>,
}

impl LargeIcon {
    /// The card may have changed.
    pub fn forget(&mut self) {
        self.last = None;
    }

    /// The icon of `source`, once read.
    pub fn of(&self, source: &Source) -> Option<Icon> {
        self.last.as_ref().filter(|read| read.source == *source).and_then(|read| read.icon.clone())
    }

    /// Whether `source` has been read, with or without an icon.
    pub fn has_read(&self, source: &Source) -> bool {
        self.last.as_ref().is_some_and(|read| read.source == *source)
    }

    /// Takes a finished reading; starts one for `source`.
    pub fn prepare(&mut self, app: &App, source: Option<&Source>) {
        if let Some(read) = self.lane.take() {
            self.last = Some(read);
        }
        let Some(source) = source.filter(|source| !self.has_read(source)) else { return };
        if !self.lane.is_free() {
            return;
        }
        let (plat, fs, source): (_, Arc<dyn Fs>, Source) = (app.plat.clone(), app.sd.clone(), source.clone());
        // Without a thread free, the next frame tries again.
        self.lane.start(app, move || {
            let icon = match &source {
                Source::File(path) => homebrew::large_icon(fs.as_ref(), path),
                Source::Title(id, media) => plat.large_icon(*id, *media),
                Source::Rom(path) => roms::large_icon(fs.as_ref(), path),
            };
            Read { source, icon }
        });
    }
}
