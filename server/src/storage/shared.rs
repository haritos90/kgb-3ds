//! The storages as folders of the shared root.

use super::Storage;
use crate::failure::Failure;
use crate::paths;

/// A storage as a folder in the shared root.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SharedFolder {
    pub storage: Storage,
    /// Without a colon, so every WebDAV client takes it.
    pub path: &'static str,
}

impl SharedFolder {
    pub fn name(self) -> &'static str {
        paths::name(self.path)
    }

    /// The refusal of a change inside; NAND's too.
    pub fn refusal(self) -> Failure {
        self.storage.refusal().unwrap_or(Failure::NandReadOnly)
    }
}

pub const SHARED_FOLDERS: [SharedFolder; 4] = [
    SharedFolder { storage: Storage::CtrNand, path: "/!ctrnand" },
    SharedFolder { storage: Storage::TwlNand, path: "/!twlnand" },
    SharedFolder { storage: Storage::GameCard, path: "/!card" },
    SharedFolder { storage: Storage::Saves, path: "/!saves" },
];

/// A shared path inside a storage's folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InFolder<'a> {
    pub folder: SharedFolder,
    /// Empty for the folder itself, else from its `/`.
    rest: &'a str,
}

impl InFolder<'_> {
    /// The same place as its storage names it.
    pub(crate) fn storage_path(self) -> String {
        format!("{}{}", self.folder.storage.root(), self.rest)
    }
}

/// The storage folder `path` leads into, if any.
pub fn in_folder(path: &str) -> Option<InFolder<'_>> {
    SHARED_FOLDERS.into_iter().find_map(|folder| {
        let rest = path.strip_prefix(folder.path)?;
        (rest.is_empty() || rest.starts_with('/')).then_some(InFolder { folder, rest })
    })
}

/// The NAND folder `path` leads into, if any.
pub fn in_nand(path: &str) -> Option<InFolder<'_>> {
    in_folder(path).filter(|found| found.folder.storage.is_nand())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_storage_folders_by_whole_names() {
        let at = |path| in_folder(path).map(|found| (found.folder.storage, found.storage_path()));
        assert_eq!(at("/!ctrnand"), Some((Storage::CtrNand, "/:ctrnand".into())));
        assert_eq!(at("/!twlnand/sys/log"), Some((Storage::TwlNand, "/:twlnand/sys/log".into())));
        assert_eq!(at("/!card/RomFS/a"), Some((Storage::GameCard, "/:gamecard/RomFS/a".into())));
        assert_eq!(at("/!saves/Dash Karts/a"), Some((Storage::Saves, "/:saves/Dash Karts/a".into())));
        for path in ["/", "/!ctrnandx", "/a/!ctrnand", "!ctrnand", "/!cards", "/!card2", "/!saves2"] {
            assert_eq!(at(path), None, "{path}");
        }
        assert!(in_nand("/!card").is_none() && in_nand("/!saves").is_none() && in_nand("/!twlnand/sys").is_some());
        assert_eq!(SHARED_FOLDERS.map(SharedFolder::name), ["!ctrnand", "!twlnand", "!card", "!saves"]);
        assert!(SHARED_FOLDERS.iter().all(|folder| paths::normalize(folder.path).as_deref() == Some(folder.path)));
        let refusals = SHARED_FOLDERS.map(SharedFolder::refusal);
        let read_only = [Failure::GameCardReadOnly, Failure::SavesReadOnly];
        assert_eq!(refusals, [[Failure::NandReadOnly; 2], read_only].concat().as_slice());
    }
}
