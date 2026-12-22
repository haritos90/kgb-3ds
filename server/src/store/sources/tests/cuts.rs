//! Power cuts between two changes of the card.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::card::dirs;
use crate::host::HostFs;
use crate::storage::STORES_FILE;

const OTHER: &str = "https://store.example.org/other.unistore";

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().map(std::result::Result::unwrap) {
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// The card as it stood before one change.
struct Cut {
    before: String,
    root: PathBuf,
}

/// A shop whose card is copied before each change.
struct Cuts {
    shop: Shop,
    is_armed: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<Cut>>>,
}

fn cuts(test: &str) -> Cuts {
    let (is_armed, seen) = (Arc::new(AtomicBool::new(false)), Arc::<Mutex<Vec<Cut>>>::default());
    let (armed, kept) = (is_armed.clone(), seen.clone());
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/store-unit").join(format!("sources-{test}"));
    let copies = root.with_file_name(format!("copies-{test}"));
    std::fs::remove_dir_all(&copies).ok();
    let at: Moment = Box::new(move |op| {
        let is_change = matches!(op, Op::Create(_) | Op::Rename(..) | Op::Remove(_));
        if is_change && armed.load(Ordering::Relaxed) {
            let mut kept = kept.locked();
            let cut = Cut { before: format!("{op:?}"), root: copies.join(kept.len().to_string()) };
            copy(&root, &cut.root);
            kept.push(cut);
        }
        None
    });
    Cuts { shop: shop_with(test, None, at), is_armed, seen }
}

impl Cuts {
    /// Does `change`; each start after a cut must read `kept`.
    fn survive<T>(&self, kept: &[StoreId], change: impl FnOnce(&Shop) -> Result<T>) {
        self.is_armed.store(true, Ordering::Relaxed);
        assert!(change(&self.shop).is_ok());
        self.is_armed.store(false, Ordering::Relaxed);
        let cuts = std::mem::take(&mut *self.seen.locked());
        assert!(!cuts.is_empty(), "nothing changed the card");
        for Cut { before, root } in cuts {
            let (system, state) = (self.shop.rig.system.clone(), self.shop.rig.state.clone());
            let next = Sources::new(system, Arc::new(HostFs::new(&root).unwrap()), state);
            // Two looks: the sweep runs between them.
            for look in ["at the start", "after the sweep"] {
                let listed = next.load().unwrap();
                for id in kept {
                    let is_read = listed.iter().any(|source| source.id == *id) && next.catalogue(*id).is_ok();
                    assert!(is_read, "cut before {before}: {id} is gone {look}");
                }
                next.work();
            }
            let left = std::fs::read_dir(root.join(&dirs::STORES[1..])).unwrap().count();
            assert_eq!(left, 2 * next.list().len(), "cut before {before}: files of no store stay");
        }
    }
}

#[test]
fn a_power_cut_while_a_store_is_added_or_removed_loses_no_other() {
    let cuts = cuts("cut-add");
    let kept = cuts.shop.stock(&[&entry("Paper")]);
    cuts.shop.serve(OTHER, &store(1, &[&entry("Stone")]));
    cuts.survive(&[kept], |shop| shop.added(OTHER));
    cuts.survive(&[kept], |shop| shop.sources.remove(StoreId::of(OTHER)));
}

#[test]
fn a_power_cut_while_a_store_is_refreshed_leaves_one_that_reads() {
    let cuts = cuts("cut-refresh");
    let id = cuts.shop.stock(&[&entry("Paper")]);
    cuts.shop.serve(OTHER, &store(1, &[&entry("Stone")]));
    let other = cuts.shop.added(OTHER).unwrap();
    cuts.shop.serve(LINK, &store(6, &[&entry("Paper"), &entry("Leaf")]));
    cuts.survive(&[id, other], |shop| shop.refreshed(id));
    // One that finds nothing new writes the list too.
    cuts.shop.serve(INFO, &own_lines(6));
    cuts.survive(&[id, other], |shop| shop.refreshed(id));
}

#[test]
fn a_missing_list_lets_no_file_go() {
    let (shop, id) = stocked("list-gone", &[&entry("Paper")]);
    std::fs::remove_file(shop.rig.root.join(&STORES_FILE[1..])).unwrap();
    let next = shop.restarted();
    next.work();
    assert_eq!((next.load().unwrap().len(), shop.files().len()), (0, 2));
    // The list in memory names it, the card does not.
    shop.sources.work();
    assert_eq!((shop.files().len(), shop.names(id)), (2, vec!["Paper".to_string()]));
    // Nor does a list of which a line is damaged.
    shop.rig.put(&STORES_FILE[1..], "\0\0\0\0");
    let next = shop.restarted();
    next.work();
    assert_eq!((next.load().unwrap().len(), shop.files().len()), (0, 2));
}

#[test]
fn an_old_store_that_cannot_come_back_is_not_swept() {
    let at: Moment = Box::new(|op| matches!(op, Op::Rename(from, _) if from.ends_with("old")).then_some(Act::Fail));
    let shop = shop_with("stuck-aside", None, at);
    let id = shop.stock(&[&entry("Paper")]);
    let aside = card::aside_path(&id.file());
    let at = |path: &str| shop.rig.root.join(&path[1..]);
    std::fs::rename(at(&id.file()), at(&aside)).unwrap();
    shop.sources.work();
    assert!(at(&aside).exists() && shop.sources.catalogue(id).is_err());
}

#[test]
fn a_listed_stores_half_file_goes_with_the_sweep() {
    let (shop, id) = stocked("half-file", &[&entry("Paper")]);
    for path in [id.file(), id.index()] {
        shop.rig.put(&card::part_path(&path)[1..], "half");
        shop.rig.put(&card::aside_path(&path)[1..], "older");
    }
    shop.sources.work();
    assert_eq!(shop.files(), [format!("{id}.index"), format!("{id}.unistore")]);
}
