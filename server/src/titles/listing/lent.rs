//! Lending the titles, whole or as far as listed.

use super::{Known, Listing};
use crate::failure::Failure;
use crate::lock::LockExt;
use crate::platform::{Media, Title};

impl Listing {
    /// Lends the titles once listed, waiting for the lock.
    pub fn with<T>(&self, read: impl FnOnce(&[Title]) -> T) -> Option<T> {
        let held = self.held.locked();
        held.is_listed().then(|| read(&held.titles))
    }

    /// Lends the titles when listed and free right now.
    pub fn with_now<T>(&self, read: impl FnOnce(&[Title]) -> T) -> Option<T> {
        self.with_known_now(|titles, is_whole| is_whole.then(|| read(titles))).flatten()
    }

    /// As `with_now`, without NAND's when they would not list.
    pub fn with_known_now<T>(&self, read: impl FnOnce(&[Title], bool) -> T) -> Option<T> {
        let held = self.held.try_locked()?;
        (held.known != Known::None).then(|| read(&held.titles, held.is_listed()))
    }

    /// Lends the titles; none while busy or unlisted.
    pub fn with_listed<T>(&self, read: impl FnOnce(&[Title]) -> T) -> T {
        let held = self.held.try_locked();
        read(held.as_ref().filter(|held| held.is_listed()).map_or(&[][..], |held| &held.titles))
    }

    /// Whether the titles are listed, or the lock is busy.
    pub fn is_listed_now(&self) -> bool {
        self.held.try_locked().is_none_or(|held| held.is_listed())
    }

    /// Whether any titles are listed, or the lock is busy.
    pub fn is_known_now(&self) -> bool {
        self.held.try_locked().is_none_or(|held| held.known != Known::None)
    }

    /// Why title `id` on `media` cannot start, if so.
    pub fn check(&self, id: u64, media: Media) -> Result<(), Failure> {
        let held = self.held.locked();
        if held.position(id, media).is_some() {
            Ok(())
        } else if held.has_all_of(media) {
            Err(Failure::UnknownTitle)
        } else {
            Err(Failure::TitlesUnread)
        }
    }
}

#[cfg(test)]
mod tests;
