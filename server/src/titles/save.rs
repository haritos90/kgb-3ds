//! The size of a title's save and extra data.

use super::installed::{content, tmd_time};
use crate::card::{TITLE_DATA, tree_bytes};
use crate::paths;
use crate::platform::Fs;
use crate::title_id;

/// Its two folder levels are named by 32 hex digits.
const ID_DIGITS: usize = 32;
/// Most such folders looked into at each level.
const ID_FOLDERS_MAX: usize = 8;
/// A title's folder of contents and metadata.
pub(super) const CONTENT: &str = "content";
/// Folder levels inside one title's extra data.
const EXTDATA_DEPTH: usize = 2;

fn is_id(name: &str) -> bool {
    name.len() == ID_DIGITS && name.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The ID-named folders in `path`; none when unreadable.
fn id_folders(fs: &dyn Fs, path: &str) -> Vec<String> {
    let mut found = Vec::new();
    let listed = fs.list(path, &mut |entry| {
        if entry.is_folder && is_id(&entry.name) {
            found.push(paths::join(path, &entry.name));
        }
        found.len() < ID_FOLDERS_MAX
    });
    listed.map_or_default(|()| found)
}

/// The console's title folder in `told`, narrow or wide letters.
pub fn root_in(told: &[u8]) -> Option<String> {
    let text: String = told.iter().filter(|byte| **byte != 0).map(|byte| char::from(*byte)).collect();
    let parts: Vec<&str> = text.split('/').collect();
    let ids = parts.windows(2).find(|pair| pair.iter().all(|part| is_id(part)))?;
    Some(paths::join(&paths::join(TITLE_DATA, ids[0]), ids[1]))
}

/// The console's own title folder, else every candidate.
pub(super) fn roots(fs: &dyn Fs) -> Vec<String> {
    if let Some(own) = fs.titles_root().filter(|own| is_folder(fs, own)) {
        return vec![own];
    }
    id_folders(fs, TITLE_DATA).into_iter().flat_map(|id0| id_folders(fs, &id0)).collect()
}

/// Where `title` would sit inside a root.
pub(super) fn folder(title: u64) -> String {
    format!("title/{:08x}/{:08x}", title_id::high(title), title_id::low(title))
}

fn is_folder(fs: &dyn Fs, path: &str) -> bool {
    fs.stat(path).is_ok_and(|found| found.is_folder)
}

/// The root of the installed `title`, by its newest copy.
fn installed_root(fs: &dyn Fs, roots: &[String], title: u64) -> Option<String> {
    let there = roots.iter().filter(|root| is_folder(fs, &content(root, title)));
    there.rev().max_by_key(|root| tmd_time(fs, &content(root, title))).cloned()
}

/// Bytes of save data `title` keeps on the card.
pub fn save_bytes(fs: &dyn Fs, title: u64) -> Option<u64> {
    let home = paths::join(&installed_root(fs, &roots(fs), title)?, &folder(title));
    tree_bytes(fs, &paths::join(&home, "data"), 0).ok().filter(|bytes| *bytes > 0)
}

/// Bytes of `title`'s extra data `id`, its own root first.
pub fn extdata_bytes(fs: &dyn Fs, title: u64, id: u64) -> Option<u64> {
    let folder = format!("extdata/{:08x}/{:08x}", title_id::high(id), title_id::low(id));
    let roots = roots(fs);
    let homes = installed_root(fs, &roots, title).into_iter().chain(roots.iter().cloned());
    let home = homes.map(|root| paths::join(&root, &folder)).find(|home| is_folder(fs, home))?;
    tree_bytes(fs, &home, EXTDATA_DEPTH).ok()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::host::HostFs;

    const ID0: &str = "0123456789abcdef0123456789abcdef";
    const ID1: &str = "00000000000000000000000000000000";

    fn card(name: &str) -> (PathBuf, HostFs) {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/titles-unit").join(name);
        std::fs::remove_dir_all(&root).ok();
        let other = root.join("Nintendo 3DS").join(ID0).join("ffffffffffffffffffffffffffffffff");
        std::fs::create_dir_all(other.join("title/00040000/00126300/data")).unwrap();
        std::fs::write(other.join("title/00040000/00126300/data/00000001.sav"), [0u8; 9]).unwrap();
        let title = root.join("Nintendo 3DS").join(ID0).join(ID1).join("title/00040000/00126300");
        std::fs::create_dir_all(title.join("content")).unwrap();
        std::fs::create_dir_all(root.join("Nintendo 3DS/Private")).unwrap();
        (title, HostFs::new(&root).unwrap())
    }

    #[test]
    fn save_data_is_read_where_the_title_is_installed() {
        let (title, fs) = card("save");
        assert_eq!(save_bytes(&fs, 0x0004_0000_0012_6300), None);
        std::fs::create_dir_all(title.join("data")).unwrap();
        std::fs::write(title.join("data/00000001.sav"), [0u8; 512]).unwrap();
        std::fs::write(title.join("data/00000002.sav"), [0u8; 100]).unwrap();
        assert_eq!(save_bytes(&fs, 0x0004_0000_0012_6300), Some(612));
        assert_eq!(save_bytes(&fs, 0x0004_0000_0005_5D00), None);
    }

    #[test]
    fn save_data_is_read_in_the_consoles_own_folder() {
        let (title, fs) = card("save-own");
        let console = title.ancestors().nth(3).unwrap().to_path_buf();
        for (root, bytes) in [(console.clone(), 512), (console.with_file_name("ffffffffffffffffffffffffffffffff"), 9)] {
            let home = root.join("title/00040000/00126300");
            for folder in ["content", "data"] {
                std::fs::create_dir_all(home.join(folder)).unwrap();
            }
            std::fs::write(home.join("data/00000001.sav"), vec![0u8; bytes]).unwrap();
        }
        for (id1, bytes) in [(ID1, 512), ("ffffffffffffffffffffffffffffffff", 9)] {
            let fs = HostFs::new(fs.root()).unwrap().with_titles_root(format!("/Nintendo 3DS/{ID0}/{id1}"));
            assert_eq!(save_bytes(&fs, 0x0004_0000_0012_6300), Some(bytes));
        }
    }

    #[test]
    fn the_consoles_folder_is_read_from_any_form_of_its_path() {
        let path = format!("/Nintendo 3DS/{ID0}/{ID1}");
        let wide = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).chain([0; 8]).collect::<Vec<u8>>();
        for told in [path.clone(), format!("sdmc:{path}/"), format!("sdmc{path}\0")] {
            assert_eq!(root_in(told.as_bytes()), Some(path.clone()));
            assert_eq!(root_in(&wide(&told)), Some(path.clone()));
        }
        for unsound in [String::new(), "sdmc:/".into(), format!("/Nintendo 3DS/{ID0}"), format!("/{ID0}/x/{ID1}")] {
            assert_eq!(root_in(unsound.as_bytes()), None, "{unsound}");
        }
    }

    #[test]
    fn extra_data_is_read_by_the_title_root_first() {
        let (title, fs) = card("extdata");
        let own = title.ancestors().nth(3).unwrap().join("extdata/00000000/00001263");
        assert_eq!(extdata_bytes(&fs, 0x0004_0000_0012_6300, 0x1263), None);
        std::fs::create_dir_all(own.join("00000000")).unwrap();
        std::fs::write(own.join("00000000/00000001"), [0u8; 300]).unwrap();
        std::fs::write(own.join("00000000/00000002"), [0u8; 20]).unwrap();
        assert_eq!(extdata_bytes(&fs, 0x0004_0000_0012_6300, 0x1263), Some(320));
        // A card game's extra data sits in any root.
        assert_eq!(extdata_bytes(&fs, 0x0004_0000_0005_5D00, 0x1263), Some(320));
        assert_eq!(extdata_bytes(&fs, 0x0004_0000_0012_6300, 0x55D), None);
    }
}
