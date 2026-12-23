//! The apps' icons, published in one file beside the table.

use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

use super::check::{Failure, Published, TABLE};
use super::signed::{mismatch, receive, unreadable};
use super::update::{Get, digest_of, not_saved};
use crate::bytes::{u32_be, u32_le, u64_be};
use crate::card::{self, read_exact_at};
use crate::lock::LockExt;
use crate::platform::Fs;
use crate::signature::Key;
use crate::state::Note;
use crate::storage::ICONS_FILE;

/// The icons' file, as published.
pub const ICONS_NAME: &str = "homebrew.icons";
/// Pixels along each side of an icon.
pub const ICON_SIDE: u32 = 48;
/// Starts the file, before the count of icons.
const MAGIC: &[u8] = b"UHI1";
const HEAD_BYTES: usize = 8;
/// An app's key, its icon's place and size.
const ENTRY_BYTES: usize = 16;
/// Most bytes of the file, with room to grow.
const MAX_FILE_BYTES: u64 = 1 << 21;
const MAX_ICONS: usize = 1 << 11;
/// More than an icon takes when nothing packs it.
const MAX_ICON_BYTES: u32 = 1 << 14;
/// Starts a PNG file, up to its width.
const PNG_START: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR";

/// Where the file holds one app's icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    app: u64,
    at: u32,
    size: u32,
}

/// The index of the kept icons, by app.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Icons {
    places: Vec<Place>,
    /// The size of the file it was read from.
    file_bytes: u64,
}

/// What names an app in the index: its name, hashed.
fn key_of(name: &str) -> u64 {
    u64_be(&Sha256::digest(name), 0).unwrap_or_default()
}

impl Place {
    /// An entry whose icon lies past the index.
    fn read(entry: &[u8], index_end: u64, file_bytes: u64) -> Option<Place> {
        let place = Place { app: u64_be(entry, 0)?, at: u32_le(entry, 8)?, size: u32_le(entry, 12)? };
        let is_inside = u64::from(place.at) >= index_end && u64::from(place.at) + u64::from(place.size) <= file_bytes;
        (is_inside && place.size <= MAX_ICON_BYTES).then_some(place)
    }
}

impl Icons {
    /// The kept file's index; empty without a sound file.
    pub fn read(fs: &dyn Fs) -> Icons {
        card::put_back(fs, ICONS_FILE).ok();
        Icons::of(fs, ICONS_FILE).unwrap_or_default()
    }

    /// The index of the file at `path`, once it holds.
    fn of(fs: &dyn Fs, path: &str) -> Result<Icons, Failure> {
        let mut file = fs.open(path).map_err(unreadable)?;
        let file_bytes = file.size();
        let mut head = [0; HEAD_BYTES];
        read_exact_at(file.as_mut(), 0, &mut head).map_err(unreadable)?;
        let count = u32_le(&head, MAGIC.len()).and_then(|count| usize::try_from(count).ok());
        let is_ours = head.starts_with(MAGIC) && file_bytes <= MAX_FILE_BYTES;
        let unsound = || Published::Icons.unreadable();
        let count = count.filter(|count| is_ours && *count <= MAX_ICONS).ok_or_else(unsound)?;
        let mut index = vec![0; count * ENTRY_BYTES];
        read_exact_at(file.as_mut(), HEAD_BYTES as u64, &mut index).map_err(unreadable)?;
        let index_end = (HEAD_BYTES + index.len()) as u64;
        let places = index.as_chunks::<ENTRY_BYTES>().0.iter().map(|entry| Place::read(entry, index_end, file_bytes));
        let places = places.collect::<Option<Vec<Place>>>().ok_or_else(unsound)?;
        if !places.is_sorted_by(|one, next| one.app < next.app) {
            return Err(unsound());
        }
        Ok(Icons { places, file_bytes })
    }

    /// How many apps have an icon.
    pub fn len(&self) -> usize {
        self.places.len()
    }

    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    fn place(&self, name: &str) -> Option<Place> {
        let at = self.places.binary_search_by_key(&key_of(name), |place| place.app).ok()?;
        self.places.get(at).copied()
    }

    /// Whether the app called `name` has an icon.
    pub fn has(&self, name: &str) -> bool {
        self.place(name).is_some()
    }

    /// The PNG of the app called `name`, from the card.
    pub fn png(&self, fs: &dyn Fs, name: &str) -> Option<Vec<u8>> {
        let place = self.place(name)?;
        let mut file = fs.open(ICONS_FILE).ok()?;
        // A check may have put another file there since.
        if file.size() != self.file_bytes {
            return None;
        }
        let mut png = vec![0; place.size as usize];
        read_exact_at(file.as_mut(), u64::from(place.at), &mut png).ok()?;
        let side = |at: usize| u32_be(&png, PNG_START.len() + at);
        let is_icon = png.starts_with(PNG_START) && [side(0), side(4)] == [Some(ICON_SIDE); 2];
        is_icon.then_some(png)
    }
}

/// The icons as last read, for checks and screens.
#[derive(Debug, Default)]
pub struct SharedIcons(Mutex<Arc<Icons>>);

impl SharedIcons {
    /// Holds the kept file's icons.
    pub fn read(fs: &dyn Fs) -> SharedIcons {
        SharedIcons(Mutex::new(Arc::new(Icons::read(fs))))
    }

    /// The icons now; another `Arc` once they changed.
    pub fn get(&self) -> Arc<Icons> {
        self.0.locked().clone()
    }

    pub fn set(&self, icons: Icons) {
        *self.0.locked() = Arc::new(icons);
    }
}

/// Fetches the icons the table names, unless kept already.
pub fn follow(fs: &dyn Fs, key: &Key, get: &mut Get<'_>) -> Result<Option<Icons>, Failure> {
    let Some(named) = TABLE.stated(fs, key).and_then(|stated| stated.icons) else { return Ok(None) };
    card::put_back(fs, ICONS_FILE).ok();
    if digest_of(fs, ICONS_FILE).is_ok_and(|digest| named.is_of(&digest)) {
        return Ok(None);
    }
    let part = card::part_path(ICONS_FILE);
    let received = get(&TABLE.url(ICONS_NAME), &mut |body| receive(fs, &part, MAX_FILE_BYTES, body));
    let kept = received.and_then(|digest| {
        if !named.is_of(&digest) {
            return Err(mismatch());
        }
        let icons = Icons::of(fs, &part)?;
        card::replace_with(fs, &part, ICONS_FILE).map_err(not_saved)?;
        Ok(icons)
    });
    if kept.is_err() {
        card::discard(fs, &part);
    }
    kept.map(Some)
}

/// A failed fetch's line in the log.
pub fn failure_note(failure: &Failure) -> Note {
    Note::homebrew_icons_failed(failure.fault())
}

#[cfg(test)]
mod tests;
