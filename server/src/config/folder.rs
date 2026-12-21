//! A card folder that screenshots or songs live in.

use crate::card::{app_path, former};
use crate::failure::Failure;
use crate::paths;
use crate::storage::Storage;

/// Where screenshots go until another folder is set.
pub const DEFAULT_FOLDER: &str = app_path!("/screenshots");
/// Where songs are until another folder is set.
pub const MUSIC_FOLDER: &str = "/music";
/// Longest folder path kept.
const FOLDER_BYTES: usize = 120;

/// A folder on the card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Folder {
    bytes: [u8; FOLDER_BYTES],
    /// A byte: the settings are copied often.
    length: u8,
}

impl Folder {
    /// The card folder `text` names.
    pub fn parse(text: &str) -> Result<Folder, Failure> {
        let text = text.trim();
        if !text.starts_with('/') {
            return Err(Failure::InvalidPath);
        }
        if Storage::of(text).is_some_and(|storage| storage != Storage::Sd) {
            return Err(Failure::NotOnCard);
        }
        let path = paths::normalize(text).ok_or(Failure::InvalidPath)?;
        let path = former::in_app_folder(&path).unwrap_or(path);
        let mut bytes = [0; FOLDER_BYTES];
        bytes.get_mut(..path.len()).ok_or(Failure::PathTooLong)?.copy_from_slice(path.as_bytes());
        let length = u8::try_from(path.len()).map_err(|_| Failure::PathTooLong)?;
        Ok(Folder { bytes, length })
    }

    /// The music folder as shipped.
    pub fn music() -> Folder {
        Folder::parse(MUSIC_FOLDER).unwrap_or_default()
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.length)]).unwrap_or_default()
    }
}

impl Default for Folder {
    fn default() -> Folder {
        Folder::parse(DEFAULT_FOLDER).unwrap_or(Folder { bytes: [0; FOLDER_BYTES], length: 0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::dirs;

    #[test]
    fn a_folder_is_absolute_on_the_card_with_valid_names() {
        let folder = |text: &str| Folder::parse(text).map(|folder| folder.as_str().to_string());
        assert_eq!(folder(" /pics//shots/ "), Ok("/pics/shots".to_string()));
        assert_eq!(folder("/"), Ok("/".to_string()));
        assert_eq!(folder("shots"), Err(Failure::InvalidPath));
        assert_eq!(folder("/a/../b"), Err(Failure::InvalidPath));
        assert_eq!(folder("/a/b?"), Err(Failure::InvalidPath));
        assert_eq!(folder("/a/b."), Err(Failure::InvalidPath));
        assert_eq!(folder(&format!("/{}", "a".repeat(FOLDER_BYTES))), Err(Failure::PathTooLong));
        let former = paths::join(&former::folder(former::IDS[0]), "shots");
        assert_eq!(folder(&former), Ok(paths::join(dirs::APP, "shots")));
    }

    #[test]
    fn a_folder_off_the_card_is_refused() {
        for root in Storage::ALL.into_iter().filter(|storage| *storage != Storage::Sd) {
            let path = format!("{}/shots", root.root().trim_end_matches('/'));
            assert_eq!(Folder::parse(&path), Err(Failure::NotOnCard), "{path}");
        }
    }

    #[test]
    fn the_default_folder_reads_back() {
        assert_eq!(Folder::default().as_str(), DEFAULT_FOLDER);
    }
}
