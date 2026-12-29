//! When titles were installed: the times of their `.tmd` files.

use std::cell::OnceCell;

use super::save::{CONTENT, folder, roots as roots_of};
use crate::paths;
use crate::platform::{Fs, Media, Title};
use crate::storage::Storage;
use crate::title_id;

/// DSiWare's TWL NAND folder: the DSi platform, then its category.
const DSI_PLATFORM: u32 = 0x0003_0000;
/// A category less its DSiWare flag.
const CATEGORY_UNFLAGGED: u32 = 0x7FFF;

/// The newest `.tmd` time in a title's content folder.
pub(super) fn tmd_time(fs: &dyn Fs, content: &str) -> Option<u64> {
    let entries = crate::card::listed(fs, content);
    let mut newest: Option<u64> = None;
    for entry in entries {
        if !entry.is_folder
            && paths::has_extension(&entry.name, &["tmd"])
            && let Some(mtime) = entry.mtime.or_else(|| fs.mtime(&paths::join(content, &entry.name)))
        {
            newest = Some(newest.map_or(mtime, |best| best.max(mtime)));
        }
    }
    newest
}

/// The content folder of `title` below `root`.
pub(super) fn content(root: &str, title: u64) -> String {
    paths::join(&paths::join(root, &folder(title)), CONTENT)
}

/// A NAND title's content folder; DSiWare's by its DSi ID.
pub(super) fn nand_content(title: u64) -> String {
    if !title_id::is_dsiware(title) {
        return content(Storage::CtrNand.root(), title);
    }
    let dsi = title_id::with_high(title, DSI_PLATFORM | (title_id::high(title) & CATEGORY_UNFLAGGED));
    content(Storage::TwlNand.root(), dsi)
}

/// Dates titles one by one, NAND's while NAND is open.
pub struct Dates<'a> {
    fs: &'a dyn Fs,
    /// Listed at the first SD title.
    roots: OnceCell<Vec<String>>,
}

impl<'a> Dates<'a> {
    pub fn new(fs: &'a dyn Fs) -> Dates<'a> {
        Dates { fs, roots: OnceCell::new() }
    }

    /// When `title` was installed, if its folder tells.
    pub fn of(&self, title: &Title) -> Option<u64> {
        let fs = self.fs;
        match title.media? {
            // Another console's folder may hold an older copy.
            Media::Sd => {
                let roots = self.roots.get_or_init(|| roots_of(fs)).iter();
                roots.filter_map(|root| tmd_time(fs, &content(root, title.id))).max()
            }
            Media::Nand => tmd_time(fs, &nand_content(title.id)),
            Media::GameCard => None,
        }
    }

    /// The same for the title `id`, where it belongs.
    pub fn of_id(&self, id: u64) -> Option<u64> {
        self.of(&Title { id, media: Some(title_id::media_for(id)), ..Title::default() })
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, SystemTime};

    use super::*;
    use crate::host::HostFs;
    use crate::storage::joined::Storages;

    const ID0: &str = "0123456789abcdef0123456789abcdef";
    const ID1: &str = "00000000000000000000000000000000";
    const HUNTERS: u64 = 0x0004_0000_0012_6300;
    const UPDATE: u64 = 0x0004_000E_0012_6300;
    const UNDATED: u64 = 0x0004_0000_0005_5D00;
    const PLAZA: u64 = 0x0004_0010_0002_1800;
    const DSIWARE: u64 = 0x0004_8004_4B4A_4F4A;
    /// 2026-11-25, and a day later.
    const INSTALLED: u64 = 1_795_564_800;
    const UPDATED: u64 = INSTALLED + 86_400;

    fn tmd(content: &Path, name: &str, seconds: u64) {
        std::fs::create_dir_all(content).unwrap();
        let file = std::fs::File::create(content.join(name)).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds)).unwrap();
    }

    fn sd_tmd(root: &Path, title: &str, name: &str, seconds: u64) {
        let console = root.join("Nintendo 3DS").join(ID0).join(ID1);
        tmd(&console.join("title").join(title).join("content"), name, seconds);
    }

    fn title(id: u64, media: Media) -> Title {
        Title { id, media: Some(media), ..Title::default() }
    }

    fn fresh(name: &str) -> PathBuf {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/titles-unit").join(name);
        std::fs::remove_dir_all(&root).ok();
        root
    }

    fn dated(fs: &dyn Fs, titles: &[Title]) -> Vec<Option<u64>> {
        let dates = Dates::new(fs);
        titles.iter().map(|title| dates.of(title)).collect()
    }

    #[test]
    fn titles_take_their_newest_tmd_time() {
        let root = fresh("installed");
        sd_tmd(&root, "00040000/00126300", "00000000.tmd", INSTALLED);
        sd_tmd(&root, "0004000e/00126300", "00000000.tmd", INSTALLED);
        sd_tmd(&root, "0004000e/00126300", "00000001.tmd", UPDATED);
        let fs = HostFs::new(&root).unwrap();
        let sd = [HUNTERS, UPDATE, UNDATED].map(|id| title(id, Media::Sd));
        let titles: Vec<Title> = sd.into_iter().chain([title(PLAZA, Media::Nand)]).collect();
        assert_eq!(dated(&fs, &titles), [Some(INSTALLED), Some(UPDATED), None, None]);
    }

    #[test]
    fn a_title_is_dated_in_the_consoles_own_folder() {
        const OTHER: &str = "ffffffffffffffffffffffffffffffff";
        for (test, own, other) in [("newer", UPDATED, INSTALLED), ("older", INSTALLED, UPDATED)] {
            let root = fresh(&format!("installed-own-{test}"));
            for (id0, seconds) in [(ID0, own), (OTHER, other)] {
                let title = root.join("Nintendo 3DS").join(id0).join(ID1).join("title/00040000/00126300");
                tmd(&title.join("content"), "00000000.tmd", seconds);
            }
            let hunters = [title(HUNTERS, Media::Sd)];
            let told = |id0: &str| {
                let own = format!("/Nintendo 3DS/{id0}/{ID1}");
                dated(&HostFs::new(&root).unwrap().with_titles_root(own), &hunters)
            };
            assert_eq!((told(ID0), told(OTHER)), (vec![Some(own)], vec![Some(other)]));
            // No folder tells: the newest copy is the likeliest.
            assert_eq!(dated(&HostFs::new(&root).unwrap(), &hunters), [Some(UPDATED)]);
            assert_eq!(told("0"), [Some(UPDATED)], "a folder that is not there");
        }
    }

    #[test]
    fn nand_titles_are_dated_while_nand_is_open() {
        let root = fresh("installed-nand");
        let (sd, ctr, twl) = (root.join("sd"), root.join("ctrnand"), root.join("twlnand"));
        sd_tmd(&sd, "00040000/00126300", "00000000.tmd", INSTALLED);
        tmd(&ctr.join("title/00040010/00021800/content"), "00000000.tmd", INSTALLED);
        tmd(&twl.join("title/00030004/4b4a4f4a/content"), "title.tmd", UPDATED);
        let open = |path: &Path, storage| -> Arc<dyn Fs> { Arc::new(HostFs::new(path).unwrap().on(storage)) };
        let card = open(&sd, Storage::Sd);
        let nand = (Some(open(&ctr, Storage::CtrNand)), Some(open(&twl, Storage::TwlNand)));
        let storages = Storages::new(card.clone()).with_nand(nand.0, nand.1);
        let all = [title(HUNTERS, Media::Sd), title(PLAZA, Media::Nand), title(DSIWARE, Media::Nand)];
        assert_eq!(dated(&storages, &all), [Some(INSTALLED), Some(INSTALLED), Some(UPDATED)]);
        assert_eq!(dated(&Storages::new(card.clone()), &all), [Some(INSTALLED), None, None]);
        assert_eq!(dated(&Storages::new(card), &[title(HUNTERS, Media::GameCard)]), [None]);
    }
}
