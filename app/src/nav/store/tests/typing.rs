//! The games searched letter by letter, on a slow card.

use std::sync::Arc;

use super::games::{DUSK, games_of, place};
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
