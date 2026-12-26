//! Adding, listing and removing stores.

use std::sync::atomic::{AtomicBool, Ordering};

use lang::Label;

use super::*;
use crate::storage::STORES_FILE;

/// Why `link` cannot join; asking first says the same.
fn refusal(shop: &Shop, link: &str) -> Failure {
    let asked = shop.sources.check(link).unwrap_err();
    let refused = shop.sources.add(link, Reach::Anywhere).unwrap_err();
    assert_eq!(asked, refused, "{link}");
    refused.failure
}

#[test]
fn an_added_store_is_listed_with_its_file_and_index() {
    let (shop, id) = stocked("add", &[&entry("Paper"), &entry("Stone")]);
    assert_eq!(shop.last(), (Kind::Download, None));
    let list = shop.sources.list();
    let [source] = list.as_slice() else { panic!("{list:?}") };
    assert_eq!((source.id, source.link.as_str(), source.title.as_str()), (id, LINK, "Lantern Skins"));
    assert_eq!((source.author.as_str(), source.revision, source.fault.clone()), ("Mika Oakes", 5, None));
    assert!(source.checked > 0 && source.info_link.as_deref() == Some(INFO));
    assert_eq!(shop.files(), [format!("{id}.index"), format!("{id}.unistore")]);
    assert_eq!(shop.read(&id.file()), store(5, &[&entry("Paper"), &entry("Stone")]).as_bytes());
    assert_eq!(shop.names(id), ["Paper", "Stone"]);
    // The next start reads the same from the card.
    let next = shop.restarted();
    assert!(next.list().is_empty());
    assert_eq!((next.load().unwrap(), next.list()), (list.clone(), list));
}

#[test]
fn an_address_has_one_spelling_and_one_identity() {
    let same = ["HTTPS://Store.Example.org:443/skins.unistore#top", " store.example.org/skins.unistore ", LINK];
    for text in same {
        assert_eq!(identity::address(text).unwrap(), LINK, "{text}");
    }
    let spelled = [
        ("/%73kins%2eunistore", "/skins.unistore"),
        ("/a/./b/../skins.unistore?", "/a/skins.unistore"),
        ("/../a/%2E%2e/skins.unistore?#x", "/skins.unistore"),
        ("/a/b/..", "/a/"),
        ("/a//b/.", "/a//b/"),
        ("", "/"),
        ("/é%c3%a9%2f?q=%7e%3d..", "/%C3%A9%C3%A9%2F?q=~%3D.."),
        ("/%%41%4%zz%", "/%25A%254%25zz%25"),
        ("/?a?b/../c", "/?a?b/../c"),
    ];
    for (typed, kept) in spelled {
        let kept = format!("https://store.example.org{kept}");
        assert_eq!(identity::address(&format!("https://store.example.org{typed}")).unwrap(), kept, "{typed}");
        assert_eq!(identity::address(&kept).unwrap(), kept, "one spelling stays as it is");
    }
    let id = StoreId::of(LINK);
    assert_eq!((id.to_string().len(), StoreId::parse(&id.to_string())), (16, Some(id)));
    for other in ["https://store.example.org/Skins.unistore", "https://store.example.org/skins.unistore?v=2"] {
        assert_ne!(StoreId::of(&identity::address(other).unwrap()), id, "{other}");
    }
    for text in ["", "0", "00000000000000000", "000000000000000g", "+00000000000000a"] {
        assert_eq!(StoreId::parse(text), None, "{text}");
    }
}

#[test]
fn the_length_of_an_address_counts_as_it_is_kept() {
    let shop = shop("long-letters");
    let at = |path: &str| format!("https://store.example.org/{path}");
    assert_eq!(refusal(&shop, &at(&"ж".repeat(200))), Failure::LinkTooLong);
    // The longest one kept outlives a start.
    let longest = "ж".repeat(166) + "a";
    let link = identity::address(&at(&longest)).unwrap();
    assert_eq!((link.len(), refusal(&shop, &at(&(longest.clone() + "a")))), (1023, Failure::LinkTooLong));
    shop.serve(&link, &store(5, &[&entry("Paper")]));
    let id = shop.added(&at(&longest)).unwrap();
    let next = shop.restarted();
    next.work();
    assert_eq!((next.load().unwrap()[0].id, shop.files().len()), (id, 2));
    let dotted = "a/../".repeat(300) + "skins.unistore";
    assert_eq!(identity::address(&at(&dotted)).unwrap(), LINK);
}

#[test]
fn addresses_that_may_not_be_asked_are_refused_unasked() {
    let shop = shop("refused");
    assert_eq!(refusal(&shop, "http://store.example.org/a.unistore"), Failure::LinkNotEncrypted);
    assert_eq!(refusal(&shop, "https://me:word@store.example.org/a"), Failure::LinkCredentials);
    assert_eq!(refusal(&shop, "ftp://store.example.org/a"), Failure::LinkUnsupported);
    assert_eq!(refusal(&shop, ""), Failure::LinkInvalid);
    assert_eq!(refusal(&shop, &format!("https://store.example.org/{}", "a".repeat(1000))), Failure::LinkTooLong);
    assert!(shop.asked().is_empty() && !shop.sources.is_waiting() && shop.rig.state.finished().is_empty());
}

#[test]
fn every_refusal_of_an_address_says_what_to_change() {
    let (shop, _) = stocked("advice", &[]);
    let advice = |link: &str| refusal(&shop, link).fix_label();
    let own = "https://db.universal-team.net/unistore/universal-db.unistore";
    let wanted = [
        ("http://store.example.org/a.unistore", Label::FixUseHttps),
        (LINK, Label::FixCheckLink),
        ("ftp://store.example.org/a", Label::FixCheckLink),
        (own, Label::FixSignedStore),
    ];
    for (link, fix) in wanted {
        assert_eq!(advice(link), fix, "{link}");
    }
    // A download that loses its encryption is no typing mistake.
    assert_eq!(Failure::NotEncrypted.fix_label(), Label::FixReportIfLasts);
}

#[test]
fn a_store_never_read_is_named_by_its_file_without_hidden_letters() {
    let names = [
        ("skins.unistore", "skins.unistore"),
        ("skins.unistore?token=secret", "skins.unistore"),
        ("%E2%80%AEsk%E2%80%8Bins.unistore", "skins.unistore"),
        ("%E2%80%8B", "store.example.org"),
        ("?token=secret", "store.example.org"),
        ("user:secret@host", "store.example.org"),
    ];
    let names = names.map(|(file, name)| (format!("https://store.example.org/{file}"), name));
    for (at, (link, name)) in names.into_iter().chain([("https://to/ken@host".into(), "***@host")]).enumerate() {
        let shop = shop(&format!("named-{at}"));
        shop.sources.add(&link, Reach::Anywhere).unwrap();
        assert_eq!(shop.sources.list()[0].title, name, "{link}");
    }
}

#[test]
fn two_adds_of_one_file_name_are_told_apart_without_their_query() {
    let shop = shop("told-apart");
    let long = "a".repeat(300);
    let rows = [
        ("https://one.example.org/skins.unistore", "one.example.org/skins.unistore"),
        ("https://two.example.org:8443/a/skins.unistore?token=secret", "two.example.org:8443/a/skins.unistore"),
        (
            "https://two.example.org/b/%E2%80%AEsk\u{202e}ins?token=secret#top",
            "two.example.org/b/%E2%80%AEsk%E2%80%AEins",
        ),
        ("https://three.example.org?token=secret", "three.example.org/"),
        ("https//user:secret/word@five.example.org/skins.unistore", "***@five.example.org/skins.unistore"),
        (&format!("https://four.example.org/{long}"), &format!("four.example.org/{long}")[..240]),
    ];
    for (link, name) in rows {
        let fault = shop.added(link).unwrap_err();
        assert_eq!(shop.last_job().job.subject, Subject::Title(name.into()), "{link}");
        assert_eq!(shown(&shop.sources.list().last().unwrap().link), name);
        assert!(!format!("{fault:?}").contains("secret"), "{fault:?}");
    }
    // Nor does where a site sends on to.
    let link = "https://five.example.org/skins.unistore?token=secret";
    shop.rig.system.sites.serve(link, Site::Moved("http://six.example.org/a?token=secret".into()));
    assert_eq!(shop.added(link).unwrap_err().detail.as_deref(), Some("http://six.example.org/a"));
    let log = shop.rig.state.with_log_since(0, |fresh| format!("{:?}", fresh.lines.collect::<Vec<_>>()));
    assert!(!log.contains("secret"), "{log}");
}

#[test]
fn stores_of_one_title_are_called_by_their_address() {
    let (shop, _) = stocked("namesakes", &[]);
    let called = |shop: &Shop| {
        let listed = shop.sources.list();
        listed.iter().map(|source| called(&listed, source, Language::DEFAULT)).collect::<Vec<_>>()
    };
    assert_eq!(called(&shop), ["Lantern Skins"]);
    let other = "https://two.example.org/skins.unistore?token=secret";
    assert_eq!(shop.sources.check(other).unwrap(), other);
    shop.serve(other, &store(5, &[]));
    let second = shop.added(other).unwrap();
    assert_eq!(called(&shop), ["store.example.org/skins.unistore", "two.example.org/skins.unistore"]);
    shop.refreshed(second).unwrap();
    assert_eq!(shop.last_job().job.subject, Subject::Title("two.example.org/skins.unistore".into()));
}

/// The store at `link`, called `title`.
fn titled(link: &str, title: &str) -> Source {
    let (id, link) = (StoreId::of(link), link.into());
    let (title, author, info_link) = (title.into(), String::new(), None);
    Source { id, link, is_new: false, title, author, revision: 1, info_link, checked: 1, fault: None }
}

#[test]
fn a_store_that_draws_like_another_or_as_kgb_is_called_by_its_address() {
    let honest = titled("https://one.example.org/a.unistore", "Lantern Skins");
    for title in ["Homebrew", "home brew", "GAMES", "Kgb", "K G B", "Lantern\u{3164}Skins", "LANTERN skins"] {
        let other = titled("https://two.example.org/b.unistore", title);
        let listed = [honest.clone(), other];
        assert_eq!(called(&listed, &listed[1], Language::DEFAULT), "two.example.org/b.unistore", "{title}");
    }
    for title in ["Homebrews", "Lantern Skins 2"] {
        let listed = [honest.clone(), titled("https://two.example.org/b.unistore", title)];
        assert_eq!(called(&listed, &listed[1], Language::DEFAULT), title);
        assert_eq!(called(&listed, &listed[0], Language::DEFAULT), "Lantern Skins");
    }
}

#[test]
fn stores_that_only_a_hidden_query_parts_are_numbered() {
    let address = "https://two.example.org/b.unistore";
    let queries = ["", "?key=1", "?key=2"].map(|query| titled(&format!("{address}{query}"), "Lantern Skins"));
    let names = |listed: &[Source]| -> Vec<String> {
        listed.iter().map(|source| called(listed, source, Language::DEFAULT)).collect()
    };
    let shown = "two.example.org/b.unistore";
    assert_eq!(names(&queries), [shown.into(), format!("(2) {shown}"), format!("(3) {shown}")]);
    // One with a title of its own needs no number.
    let own = [titled(address, "Paper Skins"), queries[1].clone(), queries[2].clone()];
    assert_eq!(names(&own), ["Paper Skins".into(), shown.into(), format!("(2) {shown}")]);
    let ports = [titled(address, "Lantern Skins"), titled("https://two.example.org:8443/b.unistore", "Lantern Skins")];
    assert_eq!(names(&ports), [shown, "two.example.org:8443/b.unistore"]);
}

#[test]
fn a_store_is_added_once() {
    let (shop, _) = stocked("once", &[]);
    assert_eq!(refusal(&shop, "store.EXAMPLE.org/skins.unistore"), Failure::StoreListed);
    let other = "https://store.example.org/other.unistore";
    shop.sources.add(other, Reach::Anywhere).unwrap();
    assert_eq!(refusal(&shop, other), Failure::StoreListed, "one that waits counts");
    // Before the first reading only the card can tell.
    let next = shop.restarted();
    next.add(LINK, Reach::Anywhere).unwrap();
    next.work();
    assert_eq!(shop.last().1.unwrap().failure, Failure::StoreListed);
    assert_eq!((next.list().len(), shop.files().len()), (1, 2));
}

#[test]
fn universal_db_is_covered_by_the_signed_table() {
    let shop = shop("covered");
    let own = "https://db.universal-team.net/unistore/universal-db.unistore";
    let fault = shop.sources.add(own, Reach::Anywhere).unwrap_err();
    assert_eq!((fault.failure, fault.detail.as_deref()), (Failure::StoreCovered, Some("Universal-DB")));
    let copy = store(5, &[&entry("Paper")]).replace("https://store.example.org/skins.unistore", own);
    shop.serve(LINK, &copy);
    assert_eq!(shop.added(LINK).unwrap_err(), fault);
    assert!(shop.files().is_empty() && shop.sources.list()[0].is_new);
}

#[test]
fn eight_stores_are_kept_and_no_ninth() {
    let shop = shop("full");
    let link = |at: usize| format!("https://store.example.org/{at}.unistore");
    (0..9).for_each(|at| shop.serve(&link(at), &store(5, &[&entry("Paper")])));
    let ids: Vec<StoreId> = (0..6).map(|at| shop.added(&link(at)).unwrap()).collect();
    shop.sources.add(&link(6), Reach::Anywhere).unwrap();
    shop.sources.add(&link(7), Reach::Anywhere).unwrap();
    assert_eq!(refusal(&shop, &link(8)), Failure::StoresFull, "those that wait count");
    shop.sources.work();
    assert_eq!((shop.sources.list().len(), shop.files().len()), (MOST_STORES, 16));
    assert_eq!(refusal(&shop, &link(8)), Failure::StoresFull);
    // One that knew nothing of them finds the card full.
    let next = shop.restarted();
    next.add(&link(8), Reach::Anywhere).unwrap();
    next.work();
    assert_eq!(shop.last().1.unwrap().failure, Failure::StoresFull);
    assert_eq!((next.list().len(), shop.files().len()), (MOST_STORES, 16));
    shop.remove(ids[0]).unwrap();
    assert!(shop.added(&link(8)).is_ok());
}

#[test]
fn a_removed_store_leaves_no_file() {
    let (shop, id) = stocked("remove", &[&entry("Paper")]);
    let other = "https://store.example.org/other.unistore";
    shop.serve(other, &store(2, &[&entry("Stone")]));
    let kept = shop.added(other).unwrap();
    shop.remove(id).unwrap();
    assert_eq!(shop.files(), [format!("{kept}.index"), format!("{kept}.unistore")]);
    assert_eq!(shop.restarted().load().unwrap().iter().map(|source| source.id).collect::<Vec<_>>(), [kept]);
    assert_eq!(shop.sources.catalogue(id).unwrap_err().failure, Failure::FileChanged);
    assert_eq!(shop.sources.refresh(id, Reach::Anywhere).unwrap_err().failure, Failure::FileChanged);
    shop.remove(id).unwrap();
}

#[test]
fn a_store_removed_while_it_waits_is_not_fetched() {
    let (shop, id) = stocked("remove-waiting", &[]);
    shop.sources.refresh(id, Reach::Anywhere).unwrap();
    shop.remove(id).unwrap();
    let asked = shop.asked().len();
    shop.sources.work();
    assert_eq!((shop.asked().len(), shop.last().1), (asked, Some(Fault::cancelled())));
    assert!(shop.files().is_empty() && shop.sources.list().is_empty());
}

#[test]
fn a_store_removed_while_it_is_fetched_stays_away() {
    // Removed as its new file is about to land.
    type Slot = Mutex<Option<(Arc<Sources>, Store, StoreId)>>;
    let slot = Arc::<Slot>::default();
    let inner = slot.clone();
    let at: Moment = Box::new(move |op| {
        let Op::Stat(path) = op else { return None };
        let held = inner.locked().take_if(|_| path.ends_with("/stores"));
        if let Some((sources, store, id)) = held {
            sources.remove(id, &store).unwrap();
        }
        None
    });
    let shop = shop_with("remove-running", None, at);
    let id = shop.stock(&[&entry("Paper")]);
    shop.serve(INFO, &own_lines(6));
    shop.serve(LINK, &store(6, &[&entry("Stone")]));
    let store = Store::new(shop.rig.installer.clone(), shop.rig.fs.clone(), shop.rig.state.clone(), Arc::default());
    *slot.locked() = Some((shop.sources.clone(), store, id));
    shop.sources.refresh(id, Reach::Anywhere).unwrap();
    // The folder is stood for again as the body arrives.
    shop.sources.work();
    assert!(slot.locked().is_none(), "the removal ran");
    assert_eq!(shop.last(), (Kind::Check, Some(Fault::cancelled())));
    assert!(shop.files().is_empty() && shop.sources.list().is_empty() && shop.restarted().load().unwrap().is_empty());
}

#[test]
fn a_store_removed_while_it_waits_is_never_asked() {
    let shop = shop("remove-new");
    shop.serve(LINK, &store(5, &[&entry("Paper")]));
    let id = shop.sources.add(LINK, Reach::Anywhere).unwrap();
    shop.remove(id).unwrap();
    shop.sources.work();
    assert_eq!((shop.last(), shop.asked().len()), ((Kind::Download, Some(Fault::cancelled())), 0));
    assert!(shop.files().is_empty() && shop.sources.list().is_empty());
}

#[test]
fn a_store_is_known_as_fetched_from_its_ask_to_its_end() {
    let (slot, seen) = (Arc::<Mutex<Option<Arc<Sources>>>>::default(), Arc::<Mutex<Vec<bool>>>::default());
    let (inner, told) = (slot.clone(), seen.clone());
    let at: Moment = Box::new(move |op| {
        if matches!(op, Op::Create(path) if path.ends_with(".unistore.kgb-part")) {
            told.locked().extend(inner.locked().as_ref().map(|sources| sources.is_fetching(StoreId::of(LINK))));
        }
        None
    });
    let shop = shop_with("fetching", None, at);
    *slot.locked() = Some(shop.sources.clone());
    shop.serve(LINK, &store(5, &[&entry("Paper")]));
    let id = shop.sources.add(LINK, Reach::Anywhere).unwrap();
    let other = StoreId::of("https://store.example.org/other.unistore");
    assert!(shop.sources.is_fetching(id) && !shop.sources.is_fetching(other), "it waits");
    shop.sources.work();
    assert_eq!((std::mem::take(&mut *seen.locked()), shop.sources.is_fetching(id)), (vec![true], false));
    // Its check counts too, until it is cancelled.
    shop.sources.refresh(id, Reach::Anywhere).unwrap();
    assert!(shop.sources.is_fetching(id));
    shop.rig.state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
    assert!(!shop.sources.is_fetching(id));
}

#[test]
fn a_store_cancelled_while_it_waits_can_be_added_again() {
    let shop = shop("again");
    let link = |at: usize| format!("https://store.example.org/{at}.unistore");
    shop.serve(&link(0), &store(5, &[&entry("Paper")]));
    // Those cancelled take no place among the eight.
    for at in (0..MOST_STORES).chain([0]) {
        let id = shop.sources.add(&link(at), Reach::Anywhere).unwrap();
        shop.remove(id).unwrap();
    }
    let id = shop.sources.add(&link(0), Reach::Anywhere).unwrap();
    assert_eq!(refusal(&shop, &link(0)), Failure::StoreListed);
    shop.sources.work();
    assert_eq!((shop.last(), shop.names(id), shop.asked().len()), ((Kind::Download, None), vec!["Paper".into()], 1));
    // A check cancelled while it waits leaves room for another.
    assert!(shop.sources.refresh(id, Reach::Anywhere).unwrap());
    shop.rig.state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
    assert!(shop.sources.refresh(id, Reach::Anywhere).unwrap());
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_store_cancelled_before_it_lands_is_not_added() {
    let shop = shop("cancel-landing");
    let text = store(5, &[&entry("Paper")]);
    let go = Arc::new(AtomicBool::new(false));
    shop.rig.system.sites.serve(LINK, Site::Paused { bytes: text.clone().into(), at: 1, go: go.clone() });
    let id = shop.sources.add(LINK, Reach::Anywhere).unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| shop.sources.work());
        wait("the part file", || shop.files().len() == 1);
        // Whole on the card, it waits here to land.
        let held = shop.sources.card.locked();
        go.store(true, Ordering::Relaxed);
        let part = shop.rig.root.join(&card::part_path(&id.file())[1..]);
        wait("its last byte", || std::fs::read(&part).is_ok_and(|bytes| bytes == text.as_bytes()));
        shop.sources.forget(id);
        drop(held);
    });
    assert_eq!(shop.last(), (Kind::Download, Some(Fault::cancelled())));
    assert!(shop.files().is_empty() && shop.sources.list().is_empty());
}

#[test]
fn a_cancel_outranks_a_failure_beside_it() {
    let state = Arc::<Mutex<Option<Arc<State>>>>::default();
    let inner = state.clone();
    let at: Moment = Box::new(move |op| {
        let is_part = matches!(op, Op::Create(path) if path.ends_with(".unistore.kgb-part"));
        let state = inner.locked().take_if(|_| is_part)?;
        state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
        Some(Act::Fail)
    });
    let shop = shop_with("cancel-fails", None, at);
    *state.locked() = Some(shop.rig.state.clone());
    shop.serve(LINK, &store(5, &[&entry("Paper")]));
    assert_eq!(shop.added(LINK), Err(Fault::cancelled()));
}

#[test]
fn a_damaged_list_keeps_its_good_lines() {
    let shop = shop("list");
    let line = |link: &str, rest: &str| format!("{link}\tSkins\tMika\t5\t\t100\t{rest}\n");
    let text = [
        line(LINK, "not_a_store\tbyte 0"),
        line("http://store.example.org/b.unistore", "\t"),
        line(LINK, "\t"),
        "damaged\n".into(),
        line("https://store.example.org/c", "\t").replace("\t5\t", "\tfive\t"),
        line("https://store.example.org/d", "not_known_here\tbecause"),
    ];
    shop.rig.put("3ds/kgb/stores-v1", &text.concat());
    let list = shop.sources.load().unwrap();
    let seen: Vec<_> = list.iter().map(|source| (source.link.as_str(), source.fault.clone())).collect();
    let fault = |failure: Failure, detail: &str| Some(Fault { failure, detail: Some(detail.into()) });
    let wanted = [
        (LINK, fault(Failure::NotAStore, "byte 0")),
        ("https://store.example.org/d", fault(Failure::Failed, "because")),
    ];
    assert_eq!(seen, wanted);
    let many: String = (0..12).map(|at| line(&format!("https://store.example.org/{at}"), "\t")).collect();
    shop.rig.put("3ds/kgb/stores-v1", &many);
    assert_eq!(shop.restarted().load().unwrap().len(), MOST_STORES);
}

#[test]
fn a_list_too_large_to_read_is_set_aside_and_logged() {
    let shop = shop("long-list");
    let most = 64 << 10;
    shop.rig.put(&STORES_FILE[1..], &"x".repeat(most));
    assert_eq!(shop.sources.load().unwrap().len(), 0);
    assert!(!shop.rig.root.join("3ds/kgb/stores-v1.bad").exists(), "one byte less is read");
    for text in ["x", "y"] {
        let long = text.repeat(most + 1);
        shop.rig.put(&STORES_FILE[1..], &long);
        let lines = shop.rig.state.log_len();
        assert_eq!((shop.restarted().load().unwrap().len(), shop.rig.state.log_len()), (0, lines + 2));
        assert!(shop.read("/3ds/kgb/stores-v1.bad") == long.as_bytes(), "the last one is kept");
    }
    shop.serve(LINK, &store(5, &[&entry("Paper")]));
    assert!(shop.added(LINK).is_ok());
}

#[test]
fn a_listed_text_changed_on_the_card_hides_no_letter() {
    let shop = shop("list-letters");
    let line = format!("{LINK}\tSa\u{202e}fe\\nStore\tMi\u{200b}ka\t5\t\t100\tnot_a_store\tby\u{202e}te\n");
    shop.rig.put(&STORES_FILE[1..], &line);
    let list = shop.sources.load().unwrap();
    let source = &list[0];
    let detail = source.fault.as_ref().unwrap().detail.as_deref();
    assert_eq!((source.title.as_str(), source.author.as_str(), detail), ("Safe Store", "Mika", Some("byte")));
}

#[test]
fn a_list_that_cannot_be_read_is_not_written_over() {
    let at: Moment = Box::new(|op| matches!(op, Op::Open(STORES_FILE)).then_some(Act::Fail));
    let shop = shop_with("unread", None, at);
    shop.rig.put("3ds/kgb/stores-v1", "kept");
    shop.rig.put("3ds/kgb/stores/0123456789abcdef.unistore", "kept");
    shop.serve(LINK, &store(5, &[]));
    let fault = shop.added(LINK).unwrap_err();
    assert_eq!(shop.sources.list()[0].fault, Some(fault), "what failed still shows");
    let listed = StoreId::of("https://store.example.org/other.unistore");
    assert!(shop.sources.load().is_err() && shop.remove(listed).is_err());
    shop.remove(StoreId::of(LINK)).unwrap();
    assert!(shop.sources.list().is_empty());
    assert_eq!((shop.read(STORES_FILE), shop.files().len()), (b"kept".to_vec(), 1));
}

#[test]
fn files_of_no_listed_store_go_with_the_next_fetch() {
    let (shop, id) = stocked("sweep", &[&entry("Paper")]);
    for name in ["0123456789abcdef.unistore.kgb-part", "0123456789abcdef.index", "notes"] {
        shop.rig.put(&format!("3ds/kgb/stores/{name}"), "x");
    }
    shop.sources.work();
    assert_eq!(shop.files(), [format!("{id}.index"), format!("{id}.unistore")]);
}
