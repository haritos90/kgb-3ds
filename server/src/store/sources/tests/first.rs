//! First fetches: what stays of those that fail.

use super::*;
use crate::storage::STORES_FILE;

fn link(at: usize) -> String {
    format!("https://store.example.org/{at}.unistore")
}

fn has_list(shop: &Shop) -> bool {
    shop.rig.root.join(&STORES_FILE[1..]).exists()
}

fn cancel_all(shop: &Shop) {
    shop.rig.state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
}

/// The listed stores' names and why each failed.
fn seen(shop: &Shop) -> Vec<(String, Option<Failure>)> {
    let failure = |source: &Source| source.fault.as_ref().map(|fault| fault.failure);
    shop.sources.list().iter().map(|source| (source.title.clone(), failure(source))).collect()
}

#[test]
fn a_first_add_that_fails_stays_until_the_next_start() {
    let shop = shop("first-fails");
    let id = shop.sources.add(LINK, Reach::Anywhere).unwrap();
    assert_eq!(seen(&shop), [("skins.unistore".into(), None)], "its section opens at once");
    shop.sources.work();
    let source = shop.sources.list()[0].clone();
    assert!(source.is_new && source.id == id && source.author.is_empty());
    assert_eq!((source.fault, seen(&shop).len()), (shop.last().1, 1));
    assert_eq!(seen(&shop), [("skins.unistore".into(), Some(Failure::SiteMissing))]);
    assert!(shop.files().is_empty() && !has_list(&shop) && shop.restarted().load().unwrap().is_empty());
    // Another store's list does not hold it either.
    let other = "https://store.example.org/other.unistore";
    shop.serve(other, &store(1, &[&entry("Stone")]));
    let kept = shop.added(other).unwrap();
    let next = shop.restarted();
    next.work();
    assert_eq!(next.load().unwrap().iter().map(|source| source.id).collect::<Vec<_>>(), [kept]);
    assert_eq!((shop.sources.list().len(), shop.files().len()), (2, 2));
}

#[test]
fn a_failed_first_add_is_tried_again() {
    let shop = shop("first-again");
    let id = shop.added(LINK).unwrap_or(StoreId::of(LINK));
    assert!(shop.refreshed(id).is_err() && shop.added(LINK).is_err());
    assert_eq!((shop.last().0, shop.asked().len(), seen(&shop).len()), (Kind::Download, 3, 1));
    shop.serve(LINK, &store(0, &[&entry("Paper")]));
    shop.refreshed(id).unwrap();
    assert_eq!((seen(&shop), shop.names(id)), (vec![("Lantern Skins".into(), None)], vec!["Paper".to_string()]));
    assert!(!shop.sources.list()[0].is_new);
    assert_eq!(shop.restarted().load().unwrap(), shop.sources.list());
    // The address alone does the same, from a failure.
    let other = "https://store.example.org/other.unistore";
    shop.added(other).unwrap_err();
    shop.serve(other, &store(1, &[]));
    assert!(shop.added(other).is_ok() && shop.sources.list().len() == 2);
    assert_eq!(shop.added(other).unwrap_err().failure, Failure::StoreListed);
}

#[test]
fn a_failed_first_add_can_be_removed_and_counts() {
    let shop = shop("first-counts");
    let ids: Vec<StoreId> = (0..MOST_STORES).map(|at| shop.sources.add(&link(at), Reach::Anywhere).unwrap()).collect();
    shop.sources.work();
    assert_eq!(seen(&shop).len(), MOST_STORES);
    let ninth = |shop: &Shop| shop.sources.add(&link(8), Reach::Anywhere).map_err(|fault| fault.failure);
    assert_eq!((ninth(&shop), shop.sources.has_room()), (Err(Failure::StoresFull), false));
    shop.remove(ids[3]).unwrap();
    assert!(shop.sources.has_room());
    assert!(shop.sources.list().iter().all(|source| source.id != ids[3]) && !has_list(&shop));
    assert_eq!(shop.sources.refresh(ids[3], Reach::Anywhere).unwrap_err().failure, Failure::FileChanged);
    assert!(ninth(&shop).is_ok());
}

#[test]
fn a_cancelled_first_add_leaves_nothing() {
    let shop = shop("first-cancelled");
    shop.sources.add(LINK, Reach::Anywhere).unwrap();
    cancel_all(&shop);
    shop.sources.work();
    assert_eq!((seen(&shop), shop.asked().len()), (Vec::new(), 0));
    // One that failed before still says why.
    let id = shop.added(LINK).unwrap_or(StoreId::of(LINK));
    let failed = seen(&shop);
    shop.sources.refresh(id, Reach::Anywhere).unwrap();
    cancel_all(&shop);
    shop.sources.work();
    assert_eq!((shop.last().1, seen(&shop)), (Some(Fault::cancelled()), failed));
}

#[test]
fn a_store_removed_and_added_again_outlives_its_cancelled_fetch() {
    let shop = shop("first-readded");
    let id = shop.sources.add(LINK, Reach::Anywhere).unwrap();
    shop.remove(id).unwrap();
    shop.sources.add(LINK, Reach::Anywhere).unwrap();
    shop.sources.work();
    assert_eq!((seen(&shop).len(), shop.asked().len()), (1, 1));
}

#[test]
fn a_store_added_while_the_list_is_written_stays() {
    let slot = Arc::<Mutex<Option<Arc<Sources>>>>::default();
    let inner = slot.clone();
    let at: Moment = Box::new(move |op| {
        let is_list = matches!(op, Op::Create(path) if path.starts_with(STORES_FILE));
        if let Some(sources) = inner.locked().take_if(|_| is_list) {
            sources.add(&link(1), Reach::Anywhere).unwrap();
        }
        None
    });
    let shop = shop_with("first-beside", None, at);
    *slot.locked() = Some(shop.sources.clone());
    shop.serve(LINK, &store(5, &[&entry("Paper")]));
    shop.sources.add(LINK, Reach::Anywhere).unwrap();
    shop.sources.work();
    assert_eq!(seen(&shop), [("Lantern Skins".into(), None), ("1.unistore".into(), Some(Failure::SiteMissing))]);
}

#[test]
fn stores_added_before_the_card_is_read_join_its_list() {
    let shop = shop("first-unread");
    for at in 0..6 {
        shop.serve(&link(at), &store(5, &[&entry("Paper")]));
        shop.added(&link(at)).unwrap();
    }
    let next = shop.restarted();
    // The first is kept already, the last finds no room.
    for at in [0, 6, 7, 8] {
        next.add(&link(at), Reach::Anywhere).unwrap();
    }
    let asked = shop.asked().len();
    next.work();
    let listed: Vec<StoreId> = next.list().iter().map(|source| source.id).collect();
    assert_eq!(listed, (0..8).map(|at| StoreId::of(&link(at))).collect::<Vec<_>>());
    assert_eq!((shop.last().1.unwrap().failure, shop.asked().len()), (Failure::StoresFull, asked + 2));
    assert_eq!((next.list()[0].fault.clone(), shop.restarted().load().unwrap().len()), (None, 6));
}

#[test]
fn a_first_add_that_cannot_be_listed_says_so() {
    let at: Moment =
        Box::new(|op| matches!(op, Op::Create(path) if path.starts_with(STORES_FILE)).then_some(Act::Fail));
    let shop = shop_with("first-unlisted", None, at);
    shop.serve(LINK, &store(5, &[&entry("Paper")]));
    let fault = shop.added(LINK).unwrap_err();
    assert!(shop.files().is_empty() && shop.sources.list()[0].is_new);
    assert_eq!(shop.sources.list()[0].fault, Some(fault));
}
