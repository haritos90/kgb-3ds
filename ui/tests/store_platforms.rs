//! Multi-platform Store lists, dynamic shelves, and discovery cards.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::canvas::record;
use ui::lang::Label;
use ui::model::controls::store::{DOWNLOAD, PLATFORM, RETRY};
use ui::model::{Bottom, Focus, Key, StoreCheck, StoreItem, Top, Touch};
use ui::screens::{redraw_bottom, redraw_top, store_shelf_chips_rest, store_shelf_pills_rest, store_titled_pills_rest};

fn drawn_words(draw: impl FnOnce() -> ui::Canvas) -> Vec<String> {
    record::start();
    draw();
    record::finish_with_texts().1.into_iter().map(|drawn| drawn.text).collect()
}

#[test]
fn retro_list_draws_platform_title_dynamic_shelves_and_star_rating() {
    let screen = sample_top("store-retro-list");
    let Top::Store(list) = &screen.body else { panic!("not a Store list") };
    assert_eq!(list.title, "GBA");
    assert_eq!(list.shelves.len(), 5);
    let words = drawn_words(|| top(&screen));
    assert!(words.iter().any(|word| word == "GBA"));
    assert!(words.iter().any(|word| word.starts_with("Most Popular")));
    assert!(words.iter().any(|word| word == "RA"));

    // Dynamic shelf pills slide cleanly to later shelves.
    let locale = samples::texts::language().locale();
    let first = store_shelf_pills_rest(locale, &list.title, &list.shelves, 0, &list.counts, "", 0);
    let last = store_shelf_pills_rest(locale, &list.title, &list.shelves, 4, &list.counts, "", 0);
    assert!(first == 0 && last > 0, "{first} {last}");

    // Titled native DS strip slides cleanly too.
    let ds_last =
        store_titled_pills_rest(locale, "DS & DSi", ui::model::StoreFilter::PlayLater, &[400, 12, 388, 4], "", 0);
    assert!(ds_last > 0);
}

#[test]
fn retro_panel_dynamic_shelf_chips_touch_and_slide_alone() {
    let shown = sample("store-retro-card");
    let Bottom::StorePanel(panel) = &shown.body else { panic!("not a Store panel") };
    let mut order = vec![Touch::Key(Key::Left)];
    order.extend((0..panel.shelves.len()).map(Touch::Filter));
    order.push(Touch::Key(Key::Right));
    assert_eq!(sweep(&shown, 150)[0], order[0]);
    assert!(sweep(&shown, 150).contains(&Touch::Filter(0)));

    let rest = store_shelf_chips_rest(&panel.shelves, panel.shelves.len() - 1, 0);
    assert!(rest >= 0);

    let mut slid = shown.clone();
    let Bottom::StorePanel(next) = &mut slid.body else { panic!("not a Store panel") };
    next.shift += 4;
    let mut canvas = bottom(&shown);
    assert!(redraw_bottom(&mut canvas, &shown, &slid));
    assert_same(&canvas, &bottom(&slid), (0, 0, 320, 240));

    // Changing shelf redraws the full panel, not chips alone.
    let Bottom::StorePanel(switched) = &mut slid.body else { panic!("not a Store panel") };
    switched.shelf_at = 2;
    assert!(!redraw_bottom(&mut canvas, &shown, &slid));
}

#[test]
fn retro_game_card_renders_rating_badges_and_collection_fact() {
    let screen = sample("store-retro-collection-card");
    let Bottom::StorePanel(panel) = &screen.body else { panic!("not a Store panel") };
    let Some(StoreItem::Game(game)) = &panel.item else { panic!("expected game card") };
    assert!(!game.rating.is_empty());
    assert!(!game.collection.is_empty());

    let words = drawn_words(|| bottom(&screen));
    assert!(words.contains(&game.rating));
    assert!(words.contains(&game.collection));
    assert!(words.iter().any(|word| word == samples::texts::language().text(Label::FactCollection)));

    let ps1 = sample("store-retro-ps1-old3ds-card");
    let ps1_words = drawn_words(|| bottom(&ps1));
    assert!(ps1_words.iter().any(|word| word == samples::texts::language().text(Label::StoreNew3dsHint)));
}

#[test]
fn uncached_and_offline_retro_states_report_cleanly_and_redraw_rows_alone() {
    let lang = samples::texts::language();
    for (name, check, expected) in [
        ("store-retro-not-downloaded", StoreCheck::NotDownloaded, Label::EmptyStoreNotDownloaded),
        ("store-retro-offline", StoreCheck::Offline, Label::EmptyStoreOffline),
    ] {
        let screen = sample_top(name);
        let Top::Store(list) = &screen.body else { panic!("not a Store list") };
        assert_eq!(list.check, check);
        let words = drawn_words(|| top(&screen));
        assert!(words.iter().any(|word| word == lang.text(expected)), "{name}: {words:?}");
    }

    assert_eq!((DOWNLOAD.key, RETRY.key, PLATFORM.key), (Key::X, Key::X, Key::Select));

    let shown = sample_top("store-retro-list");
    let mut next = shown.clone();
    next.body.set_focus(Focus::None);
    let Top::Store(list) = &mut next.body else { panic!("not a Store list") };
    list.rows.cursor = Some(2);
    let mut canvas = top(&shown);
    assert!(redraw_top(&mut canvas, &shown, &next));
    assert_same(&canvas, &top(&next), (0, 0, 400, 240));
}
