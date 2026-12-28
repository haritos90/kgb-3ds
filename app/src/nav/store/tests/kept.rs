//! The views, back as left once KGB starts again.

use std::sync::Arc;

use server::platform::Fs;
use server::storage::VIEWS_FILE;
use ui::model::StoreSection;

use super::games::{gamed, place};
use super::*;
use crate::tests::wait_until;

/// Closes `bench` as leaving KGB does; its card.
pub(super) fn close(mut bench: Bench) -> Arc<dyn Fs> {
    bench.nav.apply(&mut bench.app);
    bench.app.shut_down();
    wait_until(|| !bench.app.is_settling(), "closing");
    bench.app.flush_settings();
    bench.app.sd.clone()
}

/// KGB started again on the same card, the Store open.
fn again(bench: Bench) -> Bench {
    let bench = Bench::on(close(bench));
    bench.read_titles(&[app(ANVIL, "2.3.0"), app(EMBER, "5.0.2")]);
    opened(bench)
}

/// What View's rows say, the row in use marked.
fn choices(bench: &mut Bench) -> Vec<(String, String, bool, Option<ui::model::Switch>)> {
    bench.press(Key::Y);
    let cells = grid(bench).cells;
    bench.press(Key::B);
    cells.into_iter().map(|cell| (cell.label, cell.value, cell.is_current, cell.switch)).collect()
}

fn kept_file(bench: &Bench) -> String {
    bench.app.sd.read_all(VIEWS_FILE).map_or_default(|bytes| String::from_utf8(bytes).unwrap())
}

#[test]
fn homebrew_opens_with_the_filter_order_and_category_it_was_left_in() {
    let mut bench = stocked("store-kept-homebrew");
    show(&mut bench, StoreFilter::Installed);
    view(&mut bench, "Popularity (stars)");
    view(&mut bench, "Order");
    pick(&mut bench, "Category", "Utility");
    let (left, rows) = (choices(&mut bench), names(&mut bench));
    let mut bench = again(bench);
    let shown = list(&mut bench);
    assert_eq!((shown.section, shown.filter), (StoreSection::Homebrew, StoreFilter::Installed));
    assert_eq!(shown.summary, "Popularity ↑");
    assert_eq!((choices(&mut bench), names(&mut bench)), (left, rows));
}

#[test]
fn games_open_with_every_choice_and_play_later_with_its_own_order() {
    let mut bench = gamed("store-kept-games");
    show(&mut bench, StoreFilter::PlayLater);
    view(&mut bench, "Publisher");
    show(&mut bench, StoreFilter::NotInstalled);
    view(&mut bench, "Released");
    view(&mut bench, "One row per game");
    pick(&mut bench, "Genre", "Puzzle");
    pick(&mut bench, "Type", "3DS game");
    let (left, rows) = (choices(&mut bench), names(&mut bench));
    let mut bench = again(bench);
    bench.tap(Touch::Tab(Tab::Store));
    let shown = list(&mut bench);
    assert_eq!((shown.section, shown.filter), (StoreSection::Games, StoreFilter::NotInstalled));
    assert_eq!((choices(&mut bench), names(&mut bench)), (left, rows));
    show(&mut bench, StoreFilter::PlayLater);
    assert_eq!(list(&mut bench).summary, "Publisher ↑");
}

#[test]
fn old_views_file_with_games_section_still_loads_both_tabs() {
    let bench = Bench::new("store-kept-compat", Some(&unchecked()));
    stock(&bench, &ROWS);
    place(&bench);
    let old = "store\tsection=games\nhomebrew\tfilter=installed\tsort=name\torder=ascending\n\
        games\tfilter=not_installed\tsort=released\torder=descending\tcopies=all\nlater\tsort=publisher\torder=ascending\n";
    bench.app.sd.write_all(VIEWS_FILE, old.as_bytes()).unwrap();
    let mut bench = again(bench);
    let shown = list(&mut bench);
    assert_eq!(
        (shown.section, shown.filter, shown.summary.as_str()),
        (StoreSection::Homebrew, StoreFilter::Installed, "Name ↑")
    );
    bench.tap(Touch::Tab(Tab::Store));
    let shown = list(&mut bench);
    assert_eq!(
        (shown.section, shown.filter, shown.summary.as_str()),
        (StoreSection::Games, StoreFilter::NotInstalled, "Released ↓")
    );
    show(&mut bench, StoreFilter::PlayLater);
    assert_eq!(list(&mut bench).summary, "Publisher ↑");
}

#[test]
fn a_change_is_written_as_the_tab_closes_and_a_look_writes_nothing() {
    let mut bench = fresh("store-kept-writing");
    bench.tap(Touch::Tab(Tab::Home));
    settle(&mut bench);
    assert_eq!(kept_file(&bench), "", "nothing was chosen");
    bench.tap(Touch::Tab(Tab::Homebrew));
    view(&mut bench, "Newest");
    bench.tap(Touch::Tab(Tab::Home));
    settle(&mut bench);
    assert!(kept_file(&bench).contains("\nhomebrew\tfilter=all\tsort=newest\torder=descending\n"));
}

#[test]
fn words_it_does_not_know_and_a_category_that_went_show_every_app() {
    let bench = Bench::new("store-kept-unknown", Some(&unchecked()));
    stock(&bench, &ROWS);
    place(&bench);
    let views = "store\tsection=arcade\nhomebrew\tfilter=play_later\tsort=size\torder=descending\tcategory=gone\n\
        games\tfilter=updates\tsort=stars\tkind=theme\tgenre=chess\tcopies=\n0123\tsort=name\n\nmusic";
    bench.app.sd.write_all(VIEWS_FILE, views.as_bytes()).unwrap();
    let mut bench = again(bench);
    let shown = list(&mut bench);
    assert_eq!(
        (shown.section, shown.filter, shown.summary.as_str()),
        (StoreSection::Homebrew, StoreFilter::All, "Popularity ↓")
    );
    assert_eq!(names(&mut bench).len(), ROWS.len());
    bench.tap(Touch::Tab(Tab::Store));
    let shown = list(&mut bench);
    assert_eq!((shown.filter, shown.summary.as_str()), (StoreFilter::All, "Name ↑"));
    assert_eq!(names(&mut bench).len(), games::ALL.min(names(&mut bench).len()));
}

#[test]
fn an_app_shown_from_titles_leaves_the_filters_that_show_it() {
    let mut bench = stocked("store-kept-shown");
    show(&mut bench, StoreFilter::Installed);
    view(&mut bench, "Popularity (stars)");
    for (name, filter) in [("Ember Player", StoreFilter::Installed), ("Gem Quest", StoreFilter::All)] {
        bench.nav.show_in_homebrew(&mut bench.app, name.into());
        bench.press(Key::B);
        assert_eq!(card(&mut bench).name(), name);
        let shown = list(&mut bench);
        assert_eq!((shown.filter, shown.summary.as_str()), (filter, "Popularity ↓"));
    }
}
