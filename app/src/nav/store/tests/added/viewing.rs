//! An added store's view, back once KGB starts again.

use server::storage::{STORES_FILE, VIEWS_FILE};
use ui::model::StoreSection;

use super::kept::close;
use super::*;
use crate::tests::SlowFs;

/// KGB started again on the card of `bench`.
fn again(bench: Bench) -> Bench {
    started(close(bench))
}

/// KGB started on `sd`, its stores read, the Store open.
fn started(sd: Arc<dyn Fs>) -> Bench {
    let mut bench = Bench::on(sd);
    bench.read_titles(&[]);
    settle(&mut bench);
    wait_until(|| bench.app.stores.is_read(), "the stores");
    opened(bench)
}

#[test]
fn the_store_left_open_opens_again_in_its_own_order() {
    let mut bench = shop("added-kept-view", &[sold("Moth Radio"), sold("Glass Tides")]);
    view(&mut bench, "Order");
    let left = stands(&mut bench);
    assert_eq!(left[0].0, "Moth Radio");
    let mut bench = again(bench);
    assert_eq!(added(&mut bench).store, SHELF);
    assert_eq!(stands(&mut bench), left);
    // Homebrew keeps its own order beside it.
    bench.press(Key::Select);
    let homebrew = (StoreSection::Homebrew, "Popularity ↓".to_string());
    let shown = |list: StoreList| (list.section, list.summary);
    assert_eq!(shown(list(&mut bench)), homebrew);
    let mut bench = again(bench);
    assert_eq!(shown(list(&mut bench)), homebrew, "the section left last opens");
    bench.press(Key::Select);
    assert_eq!(stands(&mut bench), left);
}

#[test]
fn a_store_no_longer_listed_opens_homebrew_and_its_view_goes() {
    let mut bench = shop("added-kept-gone", &[sold("Moth Radio")]);
    view(&mut bench, "Order");
    let id = bench.app.stores.list()[0].id.to_string();
    let sd = close(bench);
    let views = || String::from_utf8(sd.read_all(VIEWS_FILE).unwrap()).unwrap();
    assert_eq!(views().matches(&id).count(), 2, "its section and its view");
    sd.remove_file(STORES_FILE).unwrap();
    let mut bench = started(sd.clone());
    assert_eq!(list(&mut bench).summary, "Popularity ↓");
    drop(close(bench));
    assert!(!views().contains(&id));
}

#[test]
fn stores_that_do_not_read_yet_keep_their_views() {
    let mut bench = shop("added-kept-unread", &[sold("Moth Radio"), sold("Glass Tides")]);
    view(&mut bench, "Order");
    let left = stands(&mut bench);
    let sd = SlowFs::new(close(bench));
    let kept = sd.read_all(VIEWS_FILE).unwrap();
    *sd.broken.lock().unwrap() = Some(STORES_FILE);
    let mut bench = Bench::on(sd.clone());
    bench.read_titles(&[]);
    bench = opened(bench);
    assert_eq!(list(&mut bench).section, StoreSection::Homebrew);
    bench.tap(Touch::Tab(Tab::Home));
    settle(&mut bench);
    assert_eq!(sd.read_all(VIEWS_FILE).unwrap(), kept);
    *sd.broken.lock().unwrap() = None;
    bench.tap(Touch::Tab(Tab::Homebrew));
    (0..10).for_each(|_| settle(&mut bench));
    assert_eq!(stands(&mut bench), left, "it opens once they read");
}

#[test]
fn explicit_homebrew_navigation_clears_awaited_added_store() {
    let bench = shop("added-clear-awaited", &[sold("Moth Radio"), sold("Glass Tides")]);
    let sd = SlowFs::new(close(bench));
    // Case 1: Remark 1 (System > Updates > Homebrew).
    *sd.broken.lock().unwrap() = Some(STORES_FILE);
    let mut bench = Bench::on(sd.clone());
    stock(&bench, &ROWS);
    settle(&mut bench);
    bench.nav.store.show_homebrew_updates();
    bench.tap(Touch::Tab(Tab::Homebrew));
    assert_eq!(list(&mut bench).filter, StoreFilter::Updates);
    *sd.broken.lock().unwrap() = None;
    (0..10).for_each(|_| settle(&mut bench));
    assert_eq!(list(&mut bench).filter, StoreFilter::Updates, "updates stay on Universal-DB");
    // Case 2: Titles > Show in Homebrew.
    *sd.broken.lock().unwrap() = Some(STORES_FILE);
    let mut bench = Bench::on(sd.clone());
    stock(&bench, &ROWS);
    settle(&mut bench);
    bench.nav.store.show_homebrew("Anvil Backup".into());
    bench.tap(Touch::Tab(Tab::Homebrew));
    *sd.broken.lock().unwrap() = None;
    (0..10).for_each(|_| settle(&mut bench));
    bench.press(Key::B);
    (0..4).for_each(|_| settle(&mut bench));
    assert_eq!(list(&mut bench).section, StoreSection::Homebrew, "back from Details stays on Universal-DB");
}
