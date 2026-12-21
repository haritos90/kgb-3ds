//! The most the store and its answers hold, in bytes.

use std::collections::HashSet;

use super::*;
use crate::mirror::{GATHERED_BYTES, SPAN_HEAD_BYTES, Shape};
use crate::state::mirror::budget::BUSY_BUDGET_BYTES;

/// A screen's most coded bytes: each column one literal span.
fn most_coded(shape: Shape) -> usize {
    shape.w * (SPAN_HEAD_BYTES + shape.h * 2 + shape.h.div_ceil(128))
}

/// The worst picture: both screens as large as they code.
fn worst<'a>(top: &'a [u8], bottom: &'a [u8], is_whole: bool) -> Picture<'a> {
    Picture {
        is_whole,
        top: Coded { spans: TOP.w as u32, bytes: top },
        bottom: Coded { spans: BOTTOM.w as u32, bytes: bottom },
        ..Picture::default()
    }
}

/// Distinct bytes the store and `answers` hold, write buffers included.
fn held(store: &Store, answers: &[&Parts]) -> usize {
    let mut seen = HashSet::new();
    let kept: Vec<&Arc<[u8]>> =
        store.keyframe.iter().chain(&store.ring).flat_map(|kept| [&kept.top.bytes, &kept.bottom.bytes]).collect();
    let pictures: usize = kept.iter().map(|bytes| bytes.len()).sum();
    let parts = kept.into_iter().chain(answers.iter().flat_map(|parts| parts.iter()));
    let buffers: usize = parts.filter(|bytes| seen.insert(bytes.as_ptr())).map(|bytes| bytes.len()).sum();
    let lists: usize = answers.iter().map(|parts| parts.capacity() * size_of::<Arc<[u8]>>()).sum();
    store.held() - pictures + buffers + lists + answers.len() * GATHERED_BYTES
}

#[test]
fn answers_borrow_the_store_and_the_server_holds_at_most_three_stores() {
    let (mut store, start) = (Store::default(), Instant::now());
    store.hear(1, start);
    store.hear(2, start);
    let (top, bottom) = (vec![0x5A; most_coded(TOP)], vec![0xA5; most_coded(BOTTOM)]);
    let picture = most_coded(TOP) + most_coded(BOTTOM);
    let fill = |store: &mut Store| {
        store.keep(&worst(&top, &bottom, true), start);
        store.keep(&worst(&top, &bottom, false), start);
    };
    fill(&mut store);
    assert!(store.keyframe.is_some() && store.ring.len() == 1, "a keyframe and one change past the ring's bytes");
    let first = store.answer(Plan::Keyframe, false, false, start).unwrap();
    let second = store.answer(Plan::Keyframe, false, false, start).unwrap();
    let heads = HEADER_BYTES + 2 * SCREEN_HEAD_BYTES;
    assert_eq!(first.iter().map(|part| part.len()).sum::<usize>(), 2 * picture + heads);
    let lists = 2 * first.capacity() * size_of::<Arc<[u8]>>();
    let both = held(&store, &[&first, &second]);
    assert_eq!(both, store.held() + 2 * heads + lists + 2 * GATHERED_BYTES, "two answers copy nothing");
    // The store moves on twice while both are written.
    fill(&mut store);
    let second = store.answer(Plan::Keyframe, false, false, start).unwrap();
    fill(&mut store);
    let most = held(&store, &[&first, &second]);
    eprintln!("picture {picture} B, store {} B, two answers {both} B, most {most} B", store.held());
    let most_held = store.held() + 2 * 2 * picture + 2 * heads + lists + 2 * GATHERED_BYTES;
    assert_eq!(most, most_held, "each answer keeps its own pictures alive");
    assert_eq!((picture, store.held(), both, most), (349_920, 700_256, 716_930, 2_116_610));
}

#[test]
fn leaving_and_coming_back_keeps_the_transfer_budget() {
    let (state, start, spans) = (State::new(Settings::default()), Instant::now(), heavy(90 * 1024));
    let whole = Picture { is_whole: true, top: Coded { spans: 1, bytes: &spans }, ..Picture::default() };
    let answer = |at: Instant| {
        let mut store = state.mirror.store.locked();
        store.tidy(at);
        store.hear(1, at);
        store.keep(&whole, at);
        store.answer(Plan::Keyframe, true, false, at).is_some()
    };
    assert!(answer(start), "an empty window lets one go");
    assert!(!answer(after(start, 500)), "the window is spent");
    state.leave(1);
    assert_eq!(state.picture_bytes(), 0, "what stays takes no memory");
    assert!(!answer(after(start, 1_000)), "back at once, the window is still spent");
    assert!(answer(after(start, 2_000)), "once it passed");
}

#[test]
fn an_answer_past_the_budget_goes_alone_and_holds_the_window_its_bytes_fill() {
    let (mut store, start) = (Store::default(), Instant::now());
    store.hear(1, start);
    // Four windows' worth: eight seconds at 48 KiB a second.
    let spans = heavy(3 * BUSY_BUDGET_BYTES + 1);
    store.keep(&Picture { is_whole: true, top: Coded { spans: 1, bytes: &spans }, ..Picture::default() }, start);
    assert!(store.answer(Plan::Keyframe, true, false, start).is_some(), "an empty window lets it go");
    for (millis, goes) in [(2_000, false), (7_999, false), (8_000, true)] {
        store.tidy(after(start, millis));
        assert_eq!(store.answer(Plan::Keyframe, true, false, after(start, millis)).is_some(), goes, "{millis}");
    }
}
