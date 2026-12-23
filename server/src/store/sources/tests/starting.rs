//! The check of every added store at start.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::homebrew::schedule;
use crate::period::UPDATE_CHECK_SETTLE;
use crate::storage::STORES_FILE;

const OTHERS: [&str; 2] = ["https://one.example.org/a.unistore", "https://two.example.org/b.unistore"];

/// A moment when the Homebrew list would be checked.
fn due() -> schedule::Moment {
    let uptime = UPDATE_CHECK_SETTLE.as_secs();
    schedule::Moment { uptime, has_run: false, has_wifi: true, is_held: false }
}

/// Three stores, as the next start finds them.
fn three(test: &str, at: Moment) -> (Shop, [StoreId; 3]) {
    let shop = shop_with(test, None, at);
    let first = shop.stock(&[&entry("Paper")]);
    shop.serve(INFO, &own_lines(5));
    let others = OTHERS.map(|link| {
        shop.serve(link, &store(5, &[&entry("Stone")]).replace("infoURL", "x"));
        shop.added(link).unwrap()
    });
    let sources = Arc::new(shop.restarted());
    (Shop { sources, ..shop }, [first, others[0], others[1]])
}

/// What was asked since `before` requests.
fn asked(shop: &Shop, before: usize) -> Vec<String> {
    shop.asked().split_off(before)
}

#[test]
fn every_store_is_asked_once_each_launch_by_the_homebrew_lists_rules() {
    let (shop, ids) = three("start", Box::new(|_| None));
    let before = shop.asked().len();
    assert!(!shop.sources.check_at_start(&due()), "the card was not read yet");
    shop.sources.load().unwrap();
    let early = [
        schedule::Moment { uptime: due().uptime - 1, ..due() },
        schedule::Moment { has_wifi: false, ..due() },
        schedule::Moment { is_held: true, ..due() },
    ];
    assert!(early.iter().all(|moment| !shop.sources.check_at_start(moment)));
    let set = |is_on: bool| shop.rig.state.change_settings(|settings| settings.has_list_check = is_on);
    set(false);
    assert!(!shop.sources.check_at_start(&due()) && !shop.sources.is_waiting(), "its switch is off");
    set(true);
    // One that is gone stops neither before nor after it.
    shop.rig.system.sites.serve(OTHERS[0], Site::Steps(Vec::new()));
    assert!(shop.sources.check_at_start(&due()) && ids.iter().all(|id| shop.sources.is_fetching(*id)));
    assert_eq!(shop.asked().len(), before, "queueing asks nothing");
    shop.sources.work();
    assert_eq!(asked(&shop, before), [INFO, OTHERS[0], OTHERS[1]]);
    let failures: Vec<_> = shop.sources.list().iter().map(|source| Some(source.fault.as_ref()?.failure)).collect();
    assert_eq!(failures, [None, Some(Failure::SiteMissing), None]);
    assert_eq!(shop.restarted().load().unwrap(), shop.sources.list());
    assert!(!shop.sources.check_at_start(&due()) && !shop.sources.is_waiting(), "once each launch");
}

#[test]
fn a_cancel_or_the_closing_ends_the_whole_check() {
    let (shop, _) = three("start-cancelled", Box::new(|_| None));
    let before = shop.asked().len();
    shop.sources.load().unwrap();
    let listed = shop.sources.list();
    assert!(shop.sources.check_at_start(&due()));
    shop.rig.state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
    shop.sources.work();
    // Queued as KGB closes, too late to be cancelled.
    shop.rig.state.begin_closing();
    assert!(shop.sources.refresh(listed[0].id, Reach::Anywhere).unwrap());
    shop.sources.work();
    assert_eq!((asked(&shop, before), shop.last().1), (Vec::new(), Some(Fault::cancelled())));
    assert_eq!(shop.sources.list(), listed);
}

#[test]
fn what_a_person_asks_for_goes_before_the_check_at_start() {
    let (shop, _) = three("start-behind", Box::new(|_| None));
    let before = shop.asked().len();
    shop.sources.load().unwrap();
    assert!(shop.sources.check_at_start(&due()));
    let new = ["https://three.example.org/c", "https://four.example.org/d"];
    assert!(new.iter().all(|link| shop.sources.add(link, Reach::Console).is_ok()));
    shop.sources.work();
    assert_eq!(asked(&shop, before), [new[0], new[1], INFO, OTHERS[0], OTHERS[1]]);
}

#[test]
fn stores_that_did_not_change_cost_one_write_together() {
    let writes = Arc::new(AtomicUsize::new(0));
    let count = writes.clone();
    let at: Moment = Box::new(move |op| {
        if matches!(op, Op::Create(_) | Op::Rename(..) | Op::Remove(_)) {
            let is_list = matches!(op, Op::Create(path) if path.starts_with(STORES_FILE));
            count.fetch_add(if is_list { 1 } else { 0x100 }, Ordering::Relaxed);
        }
        None
    });
    let (shop, _) = three("start-writes", at);
    OTHERS.iter().for_each(|link| shop.serve(link, &store(5, &[])));
    shop.sources.load().unwrap();
    writes.store(0, Ordering::Relaxed);
    assert!(shop.sources.check_at_start(&due()));
    shop.sources.work();
    assert_eq!(writes.load(Ordering::Relaxed) % 0x100, 1);
}
