//! HOME Menu's own list of the titles in system memory.

use std::io;

use crate::bytes::{u16_le, u64_le};
use crate::paths;
use crate::platform::Fs;
use crate::storage::container::{self, Part, Unread};

/// Holds the console's saves, in one folder.
const DATA: &str = "/data";
/// The save, which HOME Menu holds open, by region number.
const SAVES: [&str; 7] = ["00020082", "0002008F", "00020098", "00020098", "000200A1", "000200A9", "000200B1"];
const FILE: &str = "Launcher.dat";
const FILE_LEAST: u64 = 0x2490;
/// Its icons: their titles, then each one's place.
const ICONS: usize = 360;
const TITLES_AT: usize = 0x8;
const PLACES_AT: usize = 0xD9A;
const WANTED: usize = PLACES_AT + ICONS * 2;
/// The place of an icon that has none.
const NOWHERE: u16 = 1 << 15;

/// The titles HOME Menu shows from system memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HomeIcons(Vec<u64>);

impl HomeIcons {
    /// Read only from `nand`, for the console's `region`.
    pub fn read(nand: &dyn Fs, region: Option<u8>) -> Result<HomeIcons, Unread> {
        let save = region.and_then(|region| SAVES.get(usize::from(region))).ok_or(Unread::Format(Part::Region))?;
        let mut folders = Vec::new();
        nand.list(DATA, &mut |entry| {
            folders.extend(entry.is_folder.then_some(entry.name));
            true
        })
        .map_err(Unread::Closed)?;
        let open = |folder: &String| {
            let path = paths::join(&paths::join(DATA, folder), &format!("sysdata/{save}/00000000"));
            match nand.open(&path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                opened => Some(opened),
            }
        };
        let mut found: Vec<_> = folders.iter().filter_map(open).collect();
        // Of several, nothing tells the one in use.
        let (Some(file), true) = (found.pop(), found.is_empty()) else { return Err(Unread::Format(Part::Save)) };
        let (bytes, size) = container::read_file(file.map_err(Unread::Closed)?.as_mut(), FILE, WANTED)?;
        if size < FILE_LEAST {
            return Err(Unread::Format(Part::ListSize));
        }
        let icon = |at: usize| {
            let place = u16_le(&bytes, PLACES_AT + at * 2).filter(|place| *place < NOWHERE);
            place.and(u64_le(&bytes, TITLES_AT + at * 8)).filter(|title| !matches!(title, 0 | &u64::MAX))
        };
        Ok(HomeIcons((0..ICONS).filter_map(icon).collect()))
    }

    pub fn has(&self, title: u64) -> bool {
        self.0.contains(&title)
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::host::HostFs;
    use crate::storage::container::tests::holding;

    const MENU: u64 = 0x0004_8004_5352_4C41;
    const SETTINGS: u64 = 0x0004_0010_0002_2000;
    const EUROPE: Option<u8> = Some(2);

    /// A list with `icons`, each at a place or nowhere.
    pub(crate) fn list(icons: &[(u64, u16)]) -> Vec<u8> {
        let mut bytes = vec![0; FILE_LEAST as usize];
        for at in 0..ICONS {
            let (title, place) = icons.get(at).copied().unwrap_or((u64::MAX, u16::MAX));
            bytes[TITLES_AT + at * 8..][..8].copy_from_slice(&title.to_le_bytes());
            bytes[PLACES_AT + at * 2..][..2].copy_from_slice(&place.to_le_bytes());
        }
        bytes
    }

    fn root(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/home-icons-unit").join(name)
    }

    /// A NAND of `saves`: each one's folders and bytes.
    pub(crate) fn nand(name: &str, saves: &[(&str, Vec<u8>)]) -> HostFs {
        let root = root(name);
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(root.join("data")).unwrap();
        for (folder, bytes) in saves {
            let at = root.join("data").join(folder);
            std::fs::create_dir_all(&at).unwrap();
            std::fs::write(at.join("00000000"), bytes).unwrap();
        }
        HostFs::new(&root).unwrap()
    }

    fn told(nand: &HostFs, region: Option<u8>) -> String {
        HomeIcons::read(nand, region).map_or_else(|unread| unread.to_string(), |icons| icons.count().to_string())
    }

    #[test]
    fn a_title_is_on_home_menu_once_the_regions_own_list_gives_it_a_place() {
        let with = |icons: &[(u64, u16)]| holding(FILE, &list(icons));
        let saves = [
            ("0a/sysdata/0002008F", with(&[(MENU, 4)])),
            ("0a/sysdata/00020098", with(&[(SETTINGS, 0), (MENU, u16::MAX)])),
        ];
        let before = nand("regions", &saves);
        let icons = HomeIcons::read(&before, EUROPE).unwrap();
        assert_eq!((icons.has(SETTINGS), icons.has(MENU), icons.count()), (true, false, 1));
        assert!(HomeIcons::read(&before, Some(1)).unwrap().has(MENU), "another region's list");
        let after = nand("restarted", &[("0a/sysdata/00020098", with(&[(SETTINGS, 0), (MENU, 7)]))]);
        assert!(HomeIcons::read(&after, EUROPE).unwrap().has(MENU));
    }

    #[test]
    fn what_cannot_be_read_is_unknown_and_never_a_no() {
        let whole = holding(FILE, &list(&[(MENU, 1)]));
        let one = nand("one", &[("0a/sysdata/00020098", whole.clone())]);
        assert_eq!((told(&one, EUROPE).as_str(), told(&one, None).as_str()), ("1", "format Region"));
        assert_eq!((told(&one, Some(0)).as_str(), told(&one, Some(9)).as_str()), ("format Save", "format Region"));
        let two = nand("two", &[("0a/sysdata/00020098", whole.clone()), ("0b/sysdata/00020098", whole.clone())]);
        assert_eq!(told(&two, EUROPE), "format Save", "nothing tells the one in use");
        let short = nand("short", &[("0a/sysdata/00020098", holding(FILE, &list(&[])[..WANTED + 8]))]);
        assert_eq!(told(&short, EUROPE), "format ListSize");
        let mut damaged = whole;
        for byte in damaged.iter_mut().skip(0x1000).step_by(0x200) {
            *byte ^= 1;
        }
        assert!(told(&nand("damaged", &[("0a/sysdata/00020098", damaged)]), EUROPE).starts_with("hash"));
        std::fs::remove_dir_all(root("one").join("data")).unwrap();
        assert!(told(&one, EUROPE).starts_with("closed"));
    }
}
