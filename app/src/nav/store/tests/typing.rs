//! The games searched letter by letter, on a slow card.

use std::sync::Arc;

use ui::model::StoreCheck;

use super::games::{ALL, DUSK, card_name, games_of, place, select};
use super::*;
use crate::tests::{Fake, SlowFs, card as folder};

/// The Games section over `card`, its readings on threads apart.
fn gamed_on(card: &Arc<SlowFs>) -> Bench {
    let bench = Bench::on_card(card.clone(), &unchecked(), Fake::new());
    place(&bench);
    bench.list_versioned([(DUSK, 0)], Media::Sd);
    let mut bench = games_of(opened(bench));
    list(&mut bench);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    bench
}

/// Each row's name, and the text searched for.
fn found(bench: &mut Bench) -> (String, Vec<String>) {
    let shown = list_over_keys(bench);
    (shown.search, shown.rows.rows.into_iter().map(|row| row.name).collect())
}

#[test]
fn a_search_that_a_letter_overtakes_stops_at_its_next_read() {
    let card = SlowFs::new(folder("typing-overtaken"));
    let mut bench = gamed_on(&card);
    bench.tap(Touch::Search);
    let opens = card.open_gate.calls();
    type_by_touch(&mut bench, "e");
    list(&mut bench);
    let whole = card.open_gate.calls() - opens;
    card.open_gate.close();
    type_by_touch(&mut bench, "m");
    bench.screens();
    type_by_touch(&mut bench, "b");
    bench.screens();
    let (opens, turn) = (card.open_gate.calls(), play_later::turn());
    card.open_gate.release();
    assert_eq!(found(&mut bench), ("emb".into(), vec!["Ember Quartet".into()]));
    // Other tests' lists have the rows read again.
    let again = play_later::turn().wrapping_sub(turn) as usize * whole;
    let opens = card.open_gate.calls() - opens;
    assert!((whole..=whole + again).contains(&opens), "only the newest search went on: {opens}, not {whole}");
}

/// The Games section on a card of its own, the keys open.
fn searching(name: &str) -> Bench {
    let mut bench = gamed_on(&SlowFs::new(folder(name)));
    bench.tap(Touch::Search);
    bench
}

/// Puts `text` on the open line, letters and digits alike.
fn put(bench: &mut Bench, text: &str) {
    bench.nav.typed(Some(text.into()));
}

const THREE: [&str; 3] = ["Amber Hollow", "Brass Lantern", "Ember Quartet"];
const WITH_B: [&str; 4] = ["Amber Hollow", "Brass Lantern", "Cobalt Rally", "Ember Quartet"];

#[test]
fn until_the_answer_comes_the_rows_read_that_match_stay_uncounted() {
    let mut bench = searching("typing-matching");
    let held = bench.fake.lane_pause.hold();
    for (letter, text, wanted) in [("b", "b", &WITH_B[..]), ("r", "br", &THREE), ("a", "bra", &THREE[1..2])] {
        type_by_touch(&mut bench, letter);
        assert_eq!(found(&mut bench), (text.into(), wanted.iter().map(|name| (*name).into()).collect()));
        assert!(list(&mut bench).counts.is_empty(), "how many there are is not known");
    }
    finish_typing(&mut bench, "bra");
    assert!(panel(&mut bench).position.is_empty(), "nor the place among them");
    drop(held);
    assert_eq!((list(&mut bench).counts, panel(&mut bench).position), (vec![1, 0, 1, 0], "1 of 1".into()));
}

#[test]
fn with_no_row_read_that_matches_the_list_says_it_loads() {
    let mut bench = searching("typing-loading");
    let held = bench.fake.lane_pause.hold();
    put(&mut bench, "game 59");
    let shown = list_over_keys(&mut bench);
    assert_eq!((shown.check, shown.rows.total), (StoreCheck::Reading, 0));
    drop(held);
    assert_eq!(found(&mut bench).1, ["Game 59"]);
}

#[test]
fn an_answer_to_the_text_so_far_shows_until_the_newest_comes() {
    let mut bench = searching("typing-so-far");
    put(&mut bench, "game 5");
    bench.screens();
    bench.fake.workers.settle_lanes(&bench.fake.lane_pause);
    let held = bench.fake.lane_pause.hold();
    put(&mut bench, "game 59");
    assert_eq!(found(&mut bench).1, ["Game 59"], "it lies past the rows read before");
    assert!(list(&mut bench).counts.is_empty());
    drop(held);
    assert_eq!(list(&mut bench).counts[0], 1);
}

#[test]
fn a_deleted_letter_keeps_the_list_until_its_answer_comes() {
    let mut bench = searching("typing-deleted");
    put(&mut bench, "game 5");
    let whole = list_over_keys(&mut bench);
    let held = bench.fake.lane_pause.hold();
    put(&mut bench, "game");
    let kept = list_over_keys(&mut bench);
    assert_eq!((&kept.rows, kept.search.as_str(), kept.counts.len()), (&whole.rows, "game", 0));
    drop(held);
    assert!(list_over_keys(&mut bench).counts[0] > whole.counts[0]);
}

#[test]
fn cancel_before_an_answer_is_back_at_the_row_at_once() {
    let mut bench = gamed_on(&SlowFs::new(folder("typing-cancel")));
    select(&mut bench, "Game 40");
    let before = list(&mut bench);
    bench.tap(Touch::Search);
    let held = bench.fake.lane_pause.hold();
    type_by_touch(&mut bench, "br");
    assert_eq!(list_over_keys(&mut bench).rows.cursor, None, "no row near the cursor matches");
    bench.press(Key::B);
    let back = list(&mut bench);
    assert_eq!((back.rows, back.counts[0]), (before.rows, ALL));
    assert_eq!(card_name(&mut bench), "Game 40");
    drop(held);
}
