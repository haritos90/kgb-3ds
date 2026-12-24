//! Refreshes, and every way a fetch fails.

use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::storage::STORES_FILE;

/// What a failed refresh must leave as it was.
fn kept(shop: &Shop, id: StoreId) -> (Vec<u8>, Vec<u8>, Vec<String>, i64) {
    (shop.read(&id.file()), shop.read(&id.index()), shop.files(), shop.sources.list()[0].revision)
}

/// Refreshes, sure that the kept store survives.
fn failed(shop: &Shop, id: StoreId) -> Failure {
    let before = kept(shop, id);
    let fault = shop.refreshed(id).unwrap_err();
    assert!(kept(shop, id) == before, "{fault:?} left {:?}", shop.files());
    assert_eq!((shop.names(id), shop.last().0), (vec!["Paper".to_string()], Kind::Check));
    if fault.is_cancelled() {
        assert_eq!(shop.sources.list()[0].fault, None);
    } else {
        assert_eq!(shop.sources.list()[0].fault.as_ref(), Some(&fault));
        assert_eq!(shop.restarted().load().unwrap(), shop.sources.list());
    }
    fault.failure
}

#[test]
fn an_unmoved_revision_costs_one_small_request() {
    let (shop, id) = stocked("unmoved", &[&entry("Paper")]);
    let before = kept(&shop, id);
    shop.serve(INFO, &own_lines(5));
    shop.refreshed(id).unwrap();
    assert_eq!((shop.asked().split_off(1), kept(&shop, id)), (vec![INFO.to_string()], before));
    assert_eq!(shop.last(), (Kind::Check, None));
}

#[test]
fn a_store_comes_back_from_any_revision() {
    let (shop, id) = stocked("pinned", &[&entry("Paper")]);
    for (revision, name) in [(i64::MAX, "Stone"), (6, "Leaf"), (5, "Paper"), (i64::MIN, "Reed"), (0, "Moss")] {
        shop.serve(INFO, &own_lines(revision));
        shop.serve(LINK, &store(revision, &[&entry(name)]));
        shop.refreshed(id).unwrap();
        assert_eq!((shop.names(id), shop.sources.list()[0].revision), (vec![name.to_string()], revision));
    }
}

#[test]
fn an_info_address_of_another_host_is_never_asked() {
    let shop = shop("info-elsewhere");
    let elsewhere = "https://info.example.org/info.json";
    let text = |revision, name| store(revision, &[&entry(name)]).replace(INFO, elsewhere);
    shop.serve(LINK, &text(5, "Paper"));
    let id = shop.added(LINK).unwrap();
    assert_eq!(shop.sources.list()[0].info_link, None);
    shop.serve(elsewhere, &own_lines(5));
    shop.serve(LINK, &text(6, "Stone"));
    shop.refreshed(id).unwrap();
    assert_eq!((shop.names(id), shop.asked()), (vec!["Stone".to_string()], vec![LINK.to_string(); 2]));
    // Nor is one written into the list by hand.
    let list = String::from_utf8(shop.read(STORES_FILE)).unwrap().replace("\t6\t\t", &format!("\t6\t{elsewhere}\t"));
    assert!(list.contains(elsewhere), "{list}");
    shop.rig.put(&STORES_FILE[1..], &list);
    assert_eq!(shop.restarted().load().unwrap()[0].info_link, None);
    // The host alone is not enough.
    for refused in ["http://store.example.org/info.json", "https://me:word@store.example.org/info.json", ""] {
        assert_eq!(identity::own_info(LINK, refused.into()), None, "{refused}");
    }
    assert_eq!(identity::own_info(LINK, INFO.into()).as_deref(), Some(INFO));
}

#[test]
fn a_refresh_never_becomes_the_store_the_signed_table_covers() {
    let (shop, id) = stocked("becomes-covered", &[&entry("Paper")]);
    let covered = "https://db.universal-team.net/unistore/universal-db.unistore";
    shop.serve(LINK, &store(6, &[&entry("Stone")]).replace(LINK, covered));
    assert_eq!(failed(&shop, id), Failure::StoreCovered);
}

#[test]
fn a_failed_look_never_moves_the_time_of_the_last_good_one() {
    let (shop, id) = stocked("checked", &[&entry("Paper")]);
    // As if that good look were long ago.
    let list = String::from_utf8(shop.read(STORES_FILE)).unwrap();
    let checked = format!("\t{}\t", shop.sources.list()[0].checked);
    assert_eq!(list.matches(&checked).count(), 1, "{list}");
    shop.rig.put(&STORES_FILE[1..], &list.replace(&checked, "\t100\t"));
    let shop = Shop { sources: Arc::new(shop.restarted()), ..shop };
    shop.sources.load().unwrap();
    shop.rig.system.sites.serve(LINK, Site::Steps(Vec::new()));
    let fault = shop.refreshed(id).unwrap_err();
    let look = |sources: &Sources| (sources.list()[0].checked, sources.list()[0].fault.clone());
    assert_eq!(look(&shop.sources), (100, Some(fault)));
    assert_eq!(shop.restarted().load().unwrap(), shop.sources.list());
    // One that finds nothing new is a good one.
    shop.serve(INFO, &own_lines(5));
    shop.refreshed(id).unwrap();
    let (checked, fault) = look(&shop.sources);
    assert!(checked > 100 && fault.is_none());
    // A store never fetched was never looked at.
    let other = "https://store.example.org/other.unistore";
    shop.added(other).unwrap_err();
    assert_eq!(shop.sources.list()[1].checked, 0);
}

#[test]
fn a_moved_revision_brings_the_new_store() {
    let (shop, id) = stocked("moved", &[&entry("Paper")]);
    shop.serve(INFO, &own_lines(6));
    shop.serve(LINK, &store(6, &[&entry("Paper"), &entry("Stone")]).replace("Lantern Skins", "Lantern Two"));
    shop.refreshed(id).unwrap();
    assert_eq!(shop.asked().split_off(1), [INFO, LINK]);
    assert_eq!(shop.counted(), (1, 1), "a check is one item");
    let source = &shop.sources.list()[0];
    assert_eq!((source.id, source.revision, source.title.as_str()), (id, 6, "Lantern Two"));
    assert_eq!((shop.names(id), shop.files().len()), (vec!["Paper".into(), "Stone".into()], 2));
    assert_eq!(shop.restarted().load().unwrap(), shop.sources.list());
}

#[test]
fn a_file_behind_its_info_changes_nothing() {
    let (shop, id) = stocked("behind", &[&entry("Paper")]);
    let before = kept(&shop, id);
    shop.serve(INFO, &own_lines(6));
    shop.serve(LINK, &store(5, &[&entry("Stone")]));
    shop.refreshed(id).unwrap();
    assert_eq!((kept(&shop, id), shop.asked().len()), (before, 3));
}

#[test]
fn a_store_without_info_is_read_until_its_revision_shows() {
    let shop = shop("no-info");
    let plain = |revision: i64, entries: &[&str]| {
        let lines = own_lines(revision).replace("infoURL", "x");
        format!(r#"{{"storeInfo":{lines},"storeContent":[{}]}}"#, entries.join(","))
    };
    shop.serve(LINK, &plain(5, &[&entry("Paper")]));
    let id = shop.added(LINK).unwrap();
    let before = kept(&shop, id);
    // Its rest never comes, and is not waited for.
    let bytes = plain(5, &[&entry("Paper")]) + &" ".repeat(100_000);
    let paused = Site::Paused { bytes: bytes.into(), at: 8192, go: Arc::default() };
    shop.rig.system.sites.serve(LINK, paused);
    shop.refreshed(id).unwrap();
    assert_eq!((kept(&shop, id), shop.asked().len()), (before, 2));
    shop.serve(LINK, &plain(6, &[&entry("Stone")]));
    shop.refreshed(id).unwrap();
    assert_eq!((shop.names(id), shop.asked().len()), (vec!["Stone".into()], 3));
}

#[test]
fn an_info_address_that_fails_leaves_the_store_to_tell() {
    let (shop, id) = stocked("info-gone", &[&entry("Paper")]);
    shop.serve(LINK, &store(6, &[&entry("Stone")]));
    // No such file, no store's lines, then too many bytes.
    let long = " ".repeat(17 << 10) + &own_lines(7);
    for (revision, answer) in [(6, None), (7, Some("{}".to_string())), (8, Some(long))] {
        answer.iter().for_each(|answer| shop.serve(INFO, answer));
        shop.serve(LINK, &store(revision, &[&entry("Stone")]));
        shop.refreshed(id).unwrap();
        assert_eq!(shop.sources.list()[0].revision, revision);
    }
}

#[test]
fn a_kept_store_that_cannot_be_read_is_fetched_again() {
    let (shop, id) = stocked("damaged", &[&entry("Paper")]);
    shop.serve(INFO, &own_lines(5));
    let file = id.file();
    for damage in [None, Some("x"), Some(r#"{"storeContent":["#)] {
        match damage {
            None => std::fs::remove_file(shop.rig.root.join(&file[1..])).unwrap(),
            Some(text) => shop.rig.put(&file[1..], text),
        }
        assert_eq!(shop.sources.catalogue(id).unwrap_err().failure, Failure::FileChanged);
        shop.refreshed(id).unwrap();
        assert_eq!(shop.names(id), ["Paper"]);
    }
}

#[test]
fn every_failed_fetch_leaves_the_kept_store() {
    let (shop, id) = stocked("survives", &[&entry("Paper")]);
    let new = store(6, &[&entry("Stone")]);
    let body = |bytes: &str, length: Option<usize>| Site::Body {
        bytes: bytes.into(),
        length: length.map(|length| length as u64),
    };
    let whole = |text: &str| body(text, Some(text.len()));
    let long = new.clone() + &" ".repeat(4 << 20);
    let http = "http://store.example.org/skins.unistore";
    let cases = [
        ("cut", body(&new, Some(new.len() + 1)), Failure::ConnectionClosed),
        ("cut, no length", body(&new[..new.len() - 1], None), Failure::InvalidReply),
        ("empty", body("", Some(0)), Failure::InvalidReply),
        ("loop", Site::Moved(LINK.into()), Failure::TooManyRedirects),
        ("plain redirect", Site::Moved(http.into()), Failure::InsecureRedirect),
        ("this console", Site::Moved("https://127.0.0.1/a".into()), Failure::LinkToConsole),
        ("stated past the cap", body(&long, Some(long.len())), Failure::ReplyTooLarge),
        ("past the cap", body(&long, None), Failure::ReplyTooLarge),
        ("a page", whole("<html></html>"), Failure::NotAStore),
        ("another format", whole(&new.replace(r#""version":3"#, r#""version":5"#)), Failure::StoreVersion),
        ("gone", Site::Steps(Vec::new()), Failure::SiteMissing),
    ];
    for (what, site, wanted) in cases {
        shop.rig.system.sites.serve(LINK, site);
        assert_eq!(failed(&shop, id), wanted, "{what}");
    }
    shop.serve(LINK, &new);
    shop.refreshed(id).unwrap();
    assert_eq!((shop.names(id), shop.sources.list()[0].fault.clone()), (vec!["Stone".into()], None));
}

#[test]
fn a_store_may_lie_on_the_local_network_but_not_on_the_console() {
    let mut system = HostSystem::default();
    system.info.ip = "192.168.1.30".into();
    let shop = shop_on("own-address", system, None, Box::new(|_| None));
    for own in ["https://192.168.1.30/a", "https://localhost:8443/a"] {
        shop.rig.system.sites.serve(LINK, Site::Moved(own.into()));
        assert_eq!(shop.added(LINK).unwrap_err().failure, Failure::LinkToConsole, "{own}");
        assert_eq!(shop.asked().pop().as_deref(), Some(LINK));
    }
    let beside = "https://192.168.1.31/a";
    shop.rig.system.sites.serve(LINK, Site::Moved(beside.into()));
    shop.serve(beside, &store(5, &[&entry("Paper")]));
    assert!(shop.added(LINK).is_ok());
}

#[test]
fn a_store_of_just_the_cap_is_taken() {
    let (shop, id) = stocked("cap", &[&entry("Paper")]);
    let new = store(6, &[&entry("Stone")]);
    let most = new.clone() + &" ".repeat((4 << 20) - new.len());
    shop.rig.system.sites.serve(LINK, Site::Body { bytes: most.into(), length: None });
    shop.refreshed(id).unwrap();
    assert_eq!((shop.names(id), shop.read(&id.file()).len()), (vec!["Stone".into()], 4 << 20));
}

#[test]
fn a_store_that_cannot_be_added_leaves_no_file() {
    let shop = shop("add-fails");
    let new = store(5, &[&entry("Paper")]);
    let long = new.clone() + &" ".repeat(4 << 20);
    shop.serve(LINK, &long);
    assert_eq!(shop.added(LINK).unwrap_err().failure, Failure::ReplyTooLarge);
    assert_eq!(shop.counted(), (0, 0), "a stated length is refused unread");
    shop.rig.system.sites.serve(LINK, Site::Body { bytes: new.clone().into(), length: Some(new.len() as u64 + 1) });
    assert_eq!(shop.added(LINK).unwrap_err().failure, Failure::ConnectionClosed);
    assert!(shop.files().is_empty() && shop.sources.list()[0].is_new);
    shop.serve(LINK, &new);
    assert!(shop.added(LINK).is_ok(), "it can be added again");
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_cancel_midway_ends_the_fetch() {
    let (shop, id) = stocked("cancel", &[&entry("Paper")]);
    let bytes = store(6, &[&entry("Stone")]) + &" ".repeat(400_000);
    let go = Arc::new(AtomicBool::new(false));
    shop.rig.system.sites.serve(LINK, Site::Paused { bytes: bytes.into(), at: 200_000, go: go.clone() });
    let before = kept(&shop, id);
    shop.sources.refresh(id, Reach::Anywhere).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| shop.sources.work());
        wait("the part file", || shop.files().len() == 3);
        shop.rig.state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
        go.store(true, Ordering::Relaxed);
    });
    assert_eq!((shop.last(), kept(&shop, id)), ((Kind::Check, Some(Fault::cancelled())), before));
    assert_eq!(shop.sources.list()[0].fault, None);
}

#[test]
fn a_cancel_while_it_waits_asks_nothing() {
    let (shop, id) = stocked("cancel-waiting", &[&entry("Paper")]);
    shop.sources.refresh(id, Reach::Anywhere).unwrap();
    assert!(!shop.sources.refresh(id, Reach::Anywhere).unwrap(), "one check waits at a time");
    shop.rig.state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
    shop.sources.work();
    assert_eq!((shop.last().1, shop.asked().len()), (Some(Fault::cancelled()), 1));
}

#[test]
fn a_card_without_room_takes_no_store() {
    let space = Space { free: 5 << 20, total: 1 << 30 };
    let shop = shop_with("no-room", Some(space), Box::new(|_| None));
    let id = shop.stock(&[&entry("Paper")]);
    let new = store(6, &[&entry("Stone")]);
    // Without a length the largest store must fit.
    shop.rig.system.sites.serve(LINK, Site::Body { bytes: new.clone().into(), length: None });
    assert_eq!(failed(&shop, id), Failure::StorageFull);
    let long = new + &" ".repeat(2 << 20);
    shop.serve(LINK, &long);
    assert_eq!(failed(&shop, id), Failure::StorageFull);
}

#[test]
fn a_card_that_fails_midway_keeps_the_old_store() {
    let is_on = Arc::new(AtomicBool::new(false));
    let armed = is_on.clone();
    let at: Moment = Box::new(move |op| {
        let is_landing = matches!(op, Op::Rename(from, _) if from.ends_with(".unistore.kgb-part"));
        (is_landing && armed.load(Ordering::Relaxed)).then_some(Act::Fail)
    });
    let shop = shop_with("landing", None, at);
    let id = shop.stock(&[&entry("Paper")]);
    is_on.store(true, Ordering::Relaxed);
    shop.serve(LINK, &store(6, &[&entry("Stone")]));
    assert_eq!(failed(&shop, id), Failure::AccessDenied);
}

#[test]
fn an_index_that_cannot_be_written_is_made_later() {
    let at = once(Act::Fail, |op| matches!(op, Op::Create(path) if path.ends_with(".index.kgb-part")));
    let shop = shop_with("index-later", None, at);
    let id = shop.stock(&[&entry("Paper")]);
    assert_eq!(shop.files(), [format!("{id}.unistore")]);
    assert_eq!((shop.names(id), shop.files().len(), shop.asked().len()), (vec!["Paper".into()], 2, 1));
}
