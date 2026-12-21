//! Reader sizes: the place kept, L and R alone.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use std::time::{Duration, Instant};

use support::samples::log::{LOG, TYPES, lines};
use support::samples::notes::releases;
use support::samples::reader::long_log;
use ui::Language;
use ui::model::{ReaderSize, Scroll, ScrollPace, Steer};
use ui::screens::{
    Anchor, LogRows, NoteText, Outcome, ReaderInput, Source, TextSource, paragraphs, reader_input, reader_rows,
    reader_window, resize,
};

const PACE: ScrollPace = ScrollPace {
    frame: Duration::from_micros(16_667),
    step_most: Duration::from_millis(50),
    ramp_after: Duration::from_secs(1),
    ramp: Duration::from_secs(2),
};

/// Each change between two sizes, both ways.
fn changes() -> Vec<(ReaderSize, ReaderSize)> {
    let all = ReaderSize::ALL;
    all.iter().flat_map(|from| all.iter().filter(move |to| *to != from).map(move |to| (*from, *to))).collect()
}

/// The text on top; whether the view ends there.
fn place(source: &impl Source, scroll: &Scroll, size: ReaderSize) -> (Anchor, bool) {
    let window = reader_window(size);
    let first = window.first(scroll.offset());
    (source.anchor(first), scroll.offset() >= window.end(source.total()))
}

/// A share of the way down, or the end.
type Part = Option<(i32, i32)>;

/// Resizes `source` at `part`; checks the place.
fn keeps_its_place(source: &mut impl Source, (from, to): (ReaderSize, ReaderSize), part: Part, name: &str) {
    source.lay_out(from);
    let window = reader_window(from);
    let mut scroll = Scroll::default();
    let end = window.end(source.total());
    // Whatever its length, a share of it is midway.
    assert!(end >= 3 * window.pitch, "{name}: too short to stand midway");
    let offset = match part {
        Some((share, of)) => end / window.pitch * share / of * window.pitch,
        None => end,
    };
    scroll.set(offset);
    let (anchor, was_at_end) = place(source, &scroll, from);
    resize(source, &mut scroll, (from, to));
    let (after, is_at_end) = place(source, &scroll, to);
    let window = reader_window(to);
    match part {
        // At the start it stays at the start.
        Some((0, _)) => assert_eq!(scroll.offset(), 0, "{name} {from:?} to {to:?}"),
        // Midway the row on top holds the same text.
        Some(_) => {
            assert_eq!(scroll.offset() % window.pitch, 0, "{name}: a whole row on top");
            assert_eq!(window.first(scroll.offset()), source.row_of(anchor), "{name} {from:?} to {to:?}");
            assert!(after.item == anchor.item && after.at <= anchor.at, "{name} {from:?} to {to:?}");
        }
        None => assert!(was_at_end && is_at_end, "{name} {from:?} to {to:?}: the end stays the end"),
    }
}

/// Every carried note, repeated until long at any size.
fn notes() -> NoteText {
    let text = server::changes::unpack();
    let all = paragraphs(&releases(&server::changes::sections(&text)));
    let repeat = 150usize.div_ceil(all.len().max(1)).max(3);
    NoteText::new(all.iter().cycle().take(repeat * all.len()).cloned().collect(), ReaderSize::Medium)
}

/// Twenty times the sample log, every type in it.
fn log() -> LogRows {
    let mut rows = LogRows::new(ReaderSize::Medium);
    let all: Vec<_> = LOG.iter().chain(TYPES).copied().cycle().take(20 * (LOG.len() + TYPES.len())).collect();
    lines(&all).iter().for_each(|line| rows.push(line, Language::DEFAULT));
    rows
}

#[test]
fn a_new_size_keeps_the_text_on_top_in_every_source() {
    let body = [long_log(), long_log(), long_log(), long_log(), long_log(), long_log()].join("\n");
    for change in changes() {
        for part in [Some((0, 1)), Some((1, 3)), Some((2, 3)), None] {
            keeps_its_place(&mut notes(), change, part, "notes");
            let mut rows = reader_rows(&body, ReaderSize::Medium);
            keeps_its_place(&mut TextSource { body: &body, rows: &mut rows, has_tail: true }, change, part, "text");
            keeps_its_place(&mut log(), change, part, "log");
        }
    }
}

#[test]
fn r_and_l_change_the_size_and_nothing_else() {
    let now = Instant::now();
    let mut notes = notes();
    let (mut scroll, mut size) = (Scroll::default(), ReaderSize::Medium);
    scroll.set(30 * reader_window(size).pitch);
    let anchor = notes.anchor(30);
    let larger = ReaderInput { turn: 1, ..ReaderInput::default() };
    let outcome = reader_input(&mut notes, (&mut scroll, &mut size), &larger, (&PACE, now));
    assert_eq!((outcome, size), (Outcome::Resized(ReaderSize::Large), ReaderSize::Large));
    assert_eq!(notes.row_of(anchor), reader_window(size).first(scroll.offset()), "the same text on top");
    assert_eq!(scroll.target(), None, "no glide starts");
    // R steps up one size per press to the largest.
    for expected in [ReaderSize::Larger, ReaderSize::Largest] {
        let outcome = reader_input(&mut notes, (&mut scroll, &mut size), &larger, (&PACE, now));
        assert_eq!((outcome, size), (Outcome::Resized(expected), expected));
    }
    let offset = scroll.offset();
    let outcome = reader_input(&mut notes, (&mut scroll, &mut size), &larger, (&PACE, now));
    assert_eq!((outcome, size, scroll.offset()), (Outcome::Still, ReaderSize::Largest, offset));
    // L steps down through every size, then stops.
    let smaller = ReaderInput { turn: -1, ..ReaderInput::default() };
    for expected in ReaderSize::ALL.into_iter().rev().skip(1) {
        let outcome = reader_input(&mut notes, (&mut scroll, &mut size), &smaller, (&PACE, now));
        assert_eq!((outcome, size), (Outcome::Resized(expected), expected));
    }
    let offset = scroll.offset();
    let outcome = reader_input(&mut notes, (&mut scroll, &mut size), &smaller, (&PACE, now));
    assert_eq!((outcome, size, scroll.offset()), (Outcome::Still, ReaderSize::Smallest, offset));
    // B still closes; scrolling still scrolls.
    let back = ReaderInput { is_back: true, ..ReaderInput::default() };
    assert_eq!(reader_input(&mut notes, (&mut scroll, &mut size), &back, (&PACE, now)), Outcome::Closed);
    let held = ReaderInput { steer: Steer { hold: 1, ..Steer::default() }, ..ReaderInput::default() };
    let later = now + PACE.frame * 2;
    assert_eq!(reader_input(&mut notes, (&mut scroll, &mut size), &held, (&PACE, later)), Outcome::Moved);
}
