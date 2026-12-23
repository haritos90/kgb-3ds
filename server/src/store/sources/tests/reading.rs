//! A kept store's index and entries, without the network.

use super::*;
use crate::homebrew::schedule;
use crate::store::unistore::MOST_FILE_BYTES;

#[test]
fn a_stale_index_is_made_again_from_the_kept_file() {
    let (shop, id) = stocked("stale", &[&entry("Paper")]);
    let index = shop.read(&id.index());
    let path = id.index();
    std::fs::remove_file(shop.rig.root.join(&path[1..])).unwrap();
    assert_eq!((shop.names(id), shop.read(&path)), (vec!["Paper".into()], index.clone()));
    shop.rig.put(&path[1..], "damaged");
    assert_eq!((shop.names(id), shop.read(&path)), (vec!["Paper".into()], index));
    // Another file under the index of the old one.
    shop.rig.put(&id.file()[1..], &store(5, &[&entry("Stone"), &entry("Leaf")]));
    assert_eq!((shop.names(id), shop.asked().len()), (vec!["Stone".into(), "Leaf".into()], 1));
}

#[test]
fn an_index_with_impossible_counts_is_made_again() {
    let (shop, id) = stocked("impossible", &[&entry("Paper")]);
    let index = shop.read(&id.index());
    let text = String::from_utf8(index.clone()).unwrap();
    let forged = text.replacen("\t1\t0\t0\n", &format!("\t1\t{}\t1\n", usize::MAX), 1);
    assert_ne!(forged, text);
    let body = &forged[..=forged.trim_end().rfind('\n').unwrap()];
    shop.rig.put(&id.index()[1..], &format!("{body}{:08X}\n", crc32fast::hash(body.as_bytes())));
    assert_eq!((shop.names(id), shop.read(&id.index())), (vec!["Paper".into()], index));
}

#[test]
fn a_fresh_index_is_read_without_the_file() {
    let at: Moment = Box::new(|op| matches!(op, Op::Open(path) if path.ends_with(".unistore")).then_some(Act::Fail));
    let shop = shop_with("fresh", None, at);
    let id = shop.stock(&[&entry("Paper")]);
    assert_eq!(shop.names(id), ["Paper"]);
}

#[test]
fn a_file_grown_past_the_cap_is_not_read() {
    let (shop, id) = stocked("grown", &[&entry("Paper")]);
    let text = store(5, &[&entry("Paper")]);
    let grown = text.clone() + &" ".repeat(MOST_FILE_BYTES as usize + 1 - text.len());
    shop.rig.put(&id.file()[1..], &grown);
    assert_eq!(shop.sources.catalogue(id).unwrap_err().failure, Failure::FileChanged);
}

#[test]
fn an_app_opens_by_its_row() {
    let (shop, id) = stocked("open", &[&entry("Paper"), &entry("Stone")]);
    let catalogue = shop.sources.catalogue(id).unwrap();
    let opened = shop.sources.open(id, &catalogue, 1).unwrap();
    assert_eq!((opened.store, opened.app.release.name.as_str()), (id, "Stone"));
    assert_eq!(opened.app.details.scripts[0].plan.as_ref().unwrap().steps.len(), 3);
    assert_eq!(shop.sources.open(id, &catalogue, 2).unwrap_err().failure, Failure::FileChanged);
}

#[test]
fn an_app_of_a_file_that_changed_does_not_open() {
    let (shop, id) = stocked("open-changed", &[&entry("Paper"), &entry("Stone")]);
    let catalogue = shop.sources.catalogue(id).unwrap();
    shop.rig.put(&id.file()[1..], &(store(6, &[&entry("Paper"), &entry("Stone")]) + " "));
    assert_eq!(shop.sources.open(id, &catalogue, 0).unwrap_err().failure, Failure::FileChanged);
    let mut moved = shop.sources.catalogue(id).unwrap();
    moved.marks.swap(0, 1);
    assert_eq!(shop.sources.open(id, &moved, 0).unwrap_err().failure, Failure::FileChanged, "another app's place");
}

#[test]
fn an_entry_past_its_bound_is_listed_and_not_opened() {
    let notes = |bytes: usize| format!(r#"{{"info":{{"title":"{bytes}","releasenotes":"{}"}}}}"#, "n".repeat(bytes));
    let (shop, id) = stocked("large", &[&notes(200 << 10), &notes(256 << 10)]);
    let catalogue = shop.sources.catalogue(id).unwrap();
    let opened = shop.sources.open(id, &catalogue, 0).unwrap();
    assert_eq!(opened.app.details.notes.len(), 64 << 10);
    let fault = shop.sources.open(id, &catalogue, 1).unwrap_err();
    assert_eq!((fault.failure, fault.detail.as_deref()), (Failure::ReplyTooLarge, Some("256 KiB")));
}

#[test]
fn no_lock_that_a_screen_takes_is_held_over_the_card() {
    let (slot, held) = (Arc::<Mutex<Option<Arc<Sources>>>>::default(), Arc::<Mutex<Vec<String>>>::default());
    let (inner, told) = (slot.clone(), held.clone());
    let own = std::thread::current().id();
    let at: Moment = Box::new(move |op| {
        // The install queue tidies the card meanwhile.
        if std::thread::current().id() != own {
            return None;
        }
        let sources = inner.locked();
        let is_free = |sources: &Arc<Sources>| {
            sources.asks.try_lock().is_ok() && sources.running.try_lock().is_ok() && sources.list.try_lock().is_ok()
        };
        if !sources.as_ref().is_none_or(is_free) {
            told.locked().push(format!("{op:?}"));
        }
        None
    });
    let shop = shop_with("locks", None, at);
    *slot.locked() = Some(shop.sources.clone());
    let id = shop.stock(&[&entry("Paper")]);
    shop.serve(LINK, &store(6, &[&entry("Stone")]));
    shop.refreshed(id).unwrap();
    shop.sources.open(id, &shop.sources.catalogue(id).unwrap(), 0).unwrap();
    shop.rig.system.sites.serve(LINK, Site::Steps(Vec::new()));
    shop.refreshed(id).unwrap_err();
    shop.added("https://store.example.org/none").unwrap_err();
    shop.remove(id).unwrap();
    assert!(held.locked().is_empty(), "{held:?}");
    *slot.locked() = None;
}

/// The network and card workers' stack on the console.
const WORKER_STACK_BYTES: usize = 64 << 10;

#[test]
#[expect(clippy::disallowed_methods, reason = "bounded-stack host test")]
fn a_store_is_fetched_and_opened_on_a_workers_stack() {
    let shop = shop("stack");
    let work = move || {
        let id = shop.stock(&[&entry("Paper")]);
        shop.serve(INFO, &own_lines(6));
        shop.serve(LINK, &store(6, &[&entry("Paper"), &entry("Stone")]));
        let moment = schedule::Moment { uptime: u64::MAX, has_run: false, has_wifi: true, is_held: false };
        assert!(shop.sources.check_at_start(&moment));
        shop.sources.work();
        let catalogue = shop.sources.catalogue(id).unwrap();
        shop.sources.open(id, &catalogue, 1).unwrap().app.release.name
    };
    let thread = std::thread::Builder::new().stack_size(WORKER_STACK_BYTES).spawn(work).unwrap();
    assert_eq!(thread.join().unwrap(), "Stone");
}
