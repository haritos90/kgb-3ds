//! What is learnt of items off the screen thread.

use std::collections::VecDeque;
use std::io;
use std::sync::Arc;

use server::archive::{self, Inspection};
use server::failure::{Failure, Fault};
use server::file_type::Format;
use server::install::{Identity, Installer};
use server::platform::{Entry, Fs};
use server::retroarch::system::{self, System};
use server::screenshot::Part;
use server::state::Note;
use server::state::State;
use server::{card, cci, cia, ds, paths, region, smdh};
use ui::model::{FileKind, PREVIEW_HEIGHT, PREVIEW_WIDTH, Preview};
use ui::palette::MATTE;
use ui::picture::{self, Picture, PictureError, Scale, Screens};
use ui::screens::{BOTTOM, TOP};

use super::FOLDER_ENTRIES_MAX;
use super::kinds;
use super::lane::Done;
use super::prompts::Blocked;
use super::viewer::Zoomed;

/// The largest picture read.
const MAX_PICTURE_BYTES: u64 = 4 << 20;
/// The largest RAR read while browsing.
const MAX_BROWSED_RAR_BYTES: u64 = 8 << 20;
/// Findings kept for folders gone back to.
const LOOKS_KEPT: usize = 24;

/// A file as listed; findings follow its path and size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: String,
    pub size: u64,
    pub is_folder: bool,
}

impl Item {
    pub fn new(folder: &str, entry: &Entry) -> Item {
        Item { path: paths::join(folder, &entry.name), size: entry.size, is_folder: entry.is_folder }
    }

    pub fn name(&self) -> &str {
        paths::name(&self.path)
    }

    /// Whether it is the item at `path`, or inside it.
    pub fn is_at(&self, path: &str) -> bool {
        paths::is_same(&self.path, path) || paths::is_inside(path, &self.path)
    }
}

/// Why a picture is not shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unshown {
    Picture(PictureError),
    /// The card would not give the file.
    Unreadable,
}

impl From<Unshown> for Blocked {
    fn from(why: Unshown) -> Blocked {
        match why {
            Unshown::Picture(error) => Blocked::Picture(error),
            Unshown::Unreadable => Blocked::Unreadable,
        }
    }
}

/// A picture's size in pixels and a small copy.
pub struct Thumb {
    pub width: usize,
    pub height: usize,
    pub preview: Preview,
}

/// How pictures meet the screens; Y switches it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ShownAs {
    pub scale: Scale,
    /// A picture of both screens shows each on its own.
    pub splits_shots: bool,
}

impl Default for ShownAs {
    fn default() -> ShownAs {
        ShownAs { scale: Scale::default(), splits_shots: true }
    }
}

/// How a picture of both screens is shown.
pub enum Shot {
    /// On the top screen, as any picture.
    Fitted,
    /// Each screen on its own: the bottom screen's rows.
    Split(Arc<[u16]>),
}

/// A picture on the screens, and how it was made.
pub struct Shown {
    pub width: usize,
    pub height: usize,
    pub made_as: ShownAs,
    pub rows: Arc<[u16]>,
    /// Set for a picture of both screens.
    pub shot: Option<Shot>,
    /// Held while viewed; none for a split pair.
    pub picture: Option<Picture>,
    pub zoomed: Zoomed,
}

/// The other picture of a pair saved apart.
pub struct Partner {
    pub item: Item,
    /// What the picture asked for holds.
    pub part: Part,
}

/// The screen `part` of a pair fills.
fn screen(part: Part) -> (i32, i32) {
    if part == Part::Bottom { BOTTOM } else { TOP }
}

/// A pair's screens: `picture` holds `part`, `other` the rest.
fn pair(picture: Picture, part: Part, other: Option<Picture>) -> Result<Screens, Picture> {
    let Some(other) = other else { return Err(picture) };
    let (top, bottom) = if part == Part::Bottom { (&other, &picture) } else { (&picture, &other) };
    Screens::of_pair(top, bottom).ok_or(picture)
}

impl Shown {
    /// The rows `made_as` takes of `picture`; `other` reads its pair's.
    fn of(picture: Picture, half: Option<Part>, other: impl FnOnce() -> Option<Picture>, made_as: ShownAs) -> Shown {
        let (width, height, is_screens) = (picture.width, picture.height, picture.is_screens());
        let shown =
            |rows, shot, picture| Shown { width, height, made_as, rows, shot, picture, zoomed: Zoomed::default() };
        let split = match half {
            _ if !made_as.splits_shots => Err(picture),
            Some(part) => pair(picture, part, other()),
            None => picture.into_screens(),
        };
        match split {
            Ok(screens) => shown(screens.top, Some(Shot::Split(screens.bottom)), None),
            Err(picture) => {
                let rows = picture.scaled(TOP.0 as usize, TOP.1 as usize, made_as.scale, MATTE);
                // A pair that would not split offers no switch.
                let is_shot = is_screens || (half.is_some() && !made_as.splits_shots);
                shown(rows.into(), is_shot.then_some(Shot::Fitted), Some(picture))
            }
        }
    }
}

/// What an item turned out to hold.
pub enum Found {
    Nothing,
    Folder {
        items: usize,
    },
    Package(Package),
    /// The archive's contents, or why they could not be read.
    Archive(Result<Inspection, Fault>),
    /// A RAR too large to read just for browsing.
    Deferred,
    Picture(Result<Thumb, Unshown>),
    /// A DS or GBA game or save, and its folder.
    Ds(Option<String>),
    /// A cartridge image, or why it does not convert.
    Image(Result<cci::Facts, Failure>),
    /// An older system's game whose ending text shares.
    Game,
}

/// What a package installs, and the name it carries.
pub struct Package {
    pub identity: Identity,
    /// From its icon file, in the console's language.
    pub name: Option<String>,
    /// What it is locked to, such as "EUR".
    pub region: Option<String>,
    /// Empty when its files name none.
    pub product: String,
}

impl Look {
    /// Whether a look meant for browsing left work for A.
    pub fn is_deferred(&self) -> bool {
        matches!(self.found, Found::Deferred)
    }
}

pub struct Look {
    pub mtime: Option<u64>,
    pub found: Found,
}

struct Kept {
    item: Item,
    look: Look,
    /// Shown until the item is looked at again.
    is_old: bool,
}

/// The latest findings, oldest dropped first.
#[derive(Default)]
pub struct Looks(VecDeque<Kept>);

impl Looks {
    pub fn get(&self, item: &Item) -> Option<&Look> {
        self.0.iter().find(|kept| kept.item == *item).map(|kept| &kept.look)
    }

    /// Whether `item` was not looked at since it changed.
    pub fn is_due(&self, item: &Item) -> bool {
        self.0.iter().find(|kept| kept.item == *item).is_none_or(|kept| kept.is_old)
    }

    /// Entries in the folder at `path`, once counted.
    pub fn items_in(&self, path: &str) -> Option<usize> {
        let count = |kept: &Kept| match kept.look.found {
            Found::Folder { items } if kept.item.path == path => Some(items),
            _ => None,
        };
        self.0.iter().find_map(count)
    }

    pub fn keep(&mut self, item: Item, look: Look) {
        self.0.retain(|kept| kept.item != item);
        if self.0.len() >= LOOKS_KEPT {
            self.0.pop_front();
        }
        self.0.push_back(Kept { item, look, is_old: false });
    }

    pub fn forget(&mut self) {
        self.0.clear();
    }

    /// Forgets the items at `path` and inside it.
    pub fn forget_at(&mut self, path: &str) {
        self.0.retain(|kept| !kept.item.is_at(path));
    }

    /// Has folders counted again; their numbers stay meanwhile.
    pub fn look_again(&mut self, is_changed: impl Fn(&Item) -> bool) {
        for kept in self.0.iter_mut().filter(|kept| kept.item.is_folder && is_changed(&kept.item)) {
            kept.is_old = true;
        }
    }
}

/// RARs are held whole in memory to be read.
fn is_large_rar(item: &Item) -> bool {
    Format::of(item.name()) == Some(Format::Rar) && item.size > MAX_BROWSED_RAR_BYTES
}

fn read(fs: &dyn Fs, path: &str) -> io::Result<Vec<u8>> {
    card::read_capped(fs, path, MAX_PICTURE_BYTES)
}

fn decode(read: io::Result<Vec<u8>>) -> Result<Picture, Unshown> {
    let bytes = read.map_err(|error| match error.kind() {
        io::ErrorKind::FileTooLarge | io::ErrorKind::OutOfMemory => Unshown::Picture(PictureError::TooLarge),
        _ => Unshown::Unreadable,
    })?;
    picture::decode(&bytes, MATTE).map_err(Unshown::Picture)
}

fn thumb(picture: &Picture) -> Thumb {
    let rows = picture.fit(PREVIEW_WIDTH, PREVIEW_HEIGHT, MATTE);
    let preview = Preview { width: PREVIEW_WIDTH, rows: rows.into() };
    Thumb { width: picture.width, height: picture.height, preview }
}

/// What a CIA's own files tell besides `identity`.
fn package(fs: &dyn Fs, path: &str, language: usize, identity: Identity) -> Package {
    let icon = cia::read_icon(fs, path).ok().flatten().and_then(|icon| smdh::names(&icon, language));
    let name = icon.as_ref().map(|found| found.name.clone()).filter(|name| !name.is_empty());
    let bits = icon.map(|found| found.region);
    let product = cia::read_inside(fs, path).unwrap_or_default().product_code.unwrap_or_default();
    // An unlocked icon: the product code names the region.
    let code = Some(product.as_str()).filter(|code| !code.is_empty() && bits.is_none_or(|bits| bits == 0));
    Package { identity, name, region: region::label(bits, code), product }
}

/// What a browsing look is given besides the item.
pub struct Means<'a> {
    pub installer: Option<&'a Installer>,
    pub language: usize,
    /// Reads a large RAR too.
    pub is_thorough: bool,
}

/// Learns what `item` holds.
pub fn look(fs: &dyn Fs, means: &Means, item: Item) -> Done {
    let mtime = fs.stat(&item.path).ok().and_then(|found| found.mtime);
    let entry =
        Entry { name: item.name().to_string(), is_folder: item.is_folder, size: item.size, mtime, is_hidden: false };
    let path = item.path.as_str();
    let found = match kinds::of(&entry) {
        FileKind::Folder => {
            card::count(fs, path, FOLDER_ENTRIES_MAX).map_or(Found::Nothing, |items| Found::Folder { items })
        }
        FileKind::Package if kinds::is_package(&entry.name) => {
            let identity = means.installer.and_then(|installer| installer.inspect(path).ok());
            identity.map_or(Found::Nothing, |identity| Found::Package(package(fs, path, means.language, identity)))
        }
        FileKind::Package if kinds::needs_conversion(&entry.name) => {
            Found::Image(cci::inspect(fs, path, means.language).map_err(|error| Failure::of_io(&error)))
        }
        FileKind::Archive if !means.is_thorough && is_large_rar(&item) => Found::Deferred,
        FileKind::Archive => Found::Archive(archive::inspect(fs, path).map_err(|error| Fault::of_io(&error))),
        FileKind::Picture => Found::Picture(decode(read(fs, path)).map(|picture| thumb(&picture))),
        FileKind::Other if ds::is_placed(&entry.name) => Found::Ds(ds::target_of(fs, path).ok().flatten()),
        _ if System::of(path).is_some() && system::is_shared(path) && system::holds_game(fs, path) => Found::Game,
        _ => Found::Nothing,
    };
    Done::Look { item, look: Look { mtime, found } }
}

/// Decodes `item`, and its `partner` to split the screens.
pub fn show(fs: &dyn Fs, state: &State, item: Item, partner: Option<Partner>, wanted: ShownAs) -> Done {
    let bytes = read(fs, &item.path);
    if let Err(error) = &bytes
        && error.kind() != io::ErrorKind::FileTooLarge
    {
        state.log(Note::view_failed(item.name(), error));
    }
    let shown = decode(bytes).map(|picture| {
        let partner = partner.filter(|partner| picture.is_size(screen(partner.part)));
        let half = partner.as_ref().map(|partner| partner.part);
        let other = || decode(read(fs, &partner?.item.path)).ok();
        Shown::of(picture, half, other, wanted)
    });
    Done::Picture { shown, item }
}
