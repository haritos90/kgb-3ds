//! The top screen's code card and the touch screen's code.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::lang::Label;
use ui::model::*;
use ui::screens::*;
use ui::{Canvas, Language};

/// The timer's line, the sentence above, the note below.
const TIMER_LINE: Area = (8, 132, 384, 40);
const SENTENCE: Area = (14, 50, 372, 40);
const NOTE: Area = (14, 174, 372, 30);

fn timer_seconds(name: &str) -> Option<u64> {
    match sample_top(name).body {
        Top::Code(timer) => Some(timer.seconds),
        _ => None,
    }
}

#[test]
fn the_top_screen_counts_the_time_a_code_has_left_and_a_plain_address_says_nothing() {
    let seconds = ["qr", "qr-ending", "qr-full", "qr-plain"].map(timer_seconds);
    assert_eq!(seconds, [Some(161), Some(10), Some(900), None]);
    assert_eq!(seconds.into_iter().flatten().map(clock).collect::<Vec<_>>(), ["2:41", "0:10", "15:00"]);
    let language = Language::DEFAULT;
    assert_eq!(language.text(Label::QrAccessNote), "Grants one browser temporary clearance without a PIN.");
    assert_eq!(language.text(Label::QrValidFor), "This code is valid for:");
    assert_eq!(language.text(Label::QrDurationNote), "Duration of a QR code can be changed in Settings.");
    let (two_forty_one, ending, full) =
        (top(&sample_top("qr")), top(&sample_top("qr-ending")), top(&sample_top("qr-full")));
    let has_ink = |canvas: &Canvas, area| pixels(canvas, area).iter().any(|pixel| *pixel != packed(PANEL));
    assert!([&two_forty_one, &ending, &full].into_iter().all(|canvas| has_ink(canvas, TIMER_LINE)));
    // Only the timer's line changes between seconds.
    assert_ne!(pixels(&two_forty_one, TIMER_LINE), pixels(&ending, TIMER_LINE));
    assert_same(&two_forty_one, &ending, (0, 0, 400, 132));
    assert_same(&ending, &full, (0, 0, 400, 132));
    // The note under it stays the same each second.
    assert!([&two_forty_one, &ending, &full].into_iter().all(|canvas| has_ink(canvas, NOTE)));
    assert_same(&two_forty_one, &ending, (0, 172, 400, 44));
    assert_same(&ending, &full, (0, 172, 400, 44));
    // Without a ticket the top screen stays Home's.
    assert!(matches!(sample_top("qr-plain").body, Top::Home(_)));
}

#[test]
fn the_touch_screen_holds_only_the_code() {
    let code = |name: &str| bottom(&sample(name));
    for name in ["qr", "qr-port", "qr-plain"] {
        // Left of the code and under the back button: nothing.
        assert_plain(&code(name), (0, 38, 60, 202), BG);
    }
}

#[test]
fn a_longer_language_wraps_the_sentence_above_the_label() {
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    canvas.set_language(Language::PSEUDO);
    draw_top(&mut canvas, &sample_top("qr-full"));
    assert!(pixels(&canvas, SENTENCE).iter().any(|pixel| *pixel != packed(PANEL)));
    // The sentence ends before the label starts.
    assert_plain(&canvas, (8, 90, 384, 18), PANEL);
    assert!(pixels(&canvas, TIMER_LINE).iter().any(|pixel| *pixel != packed(PANEL)));
}

#[test]
fn a_longer_language_wraps_the_note_whole_inside_the_card() {
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    canvas.set_language(Language::PSEUDO);
    ui::canvas::record::start();
    draw_top(&mut canvas, &sample_top("qr-full"));
    let (clips, texts) = ui::canvas::record::finish_with_texts();
    let note = Language::PSEUDO.text(Label::QrDurationNote);
    let rows: Vec<&str> = texts.iter().map(|text| text.text.as_str()).filter(|text| note.contains(text)).collect();
    assert_eq!(rows.join(" "), note, "every word shows");
    assert!(clips.iter().all(|clip| !note.contains(&clip.whole)), "{rows:?}: none cut");
    // The card's padding stays clear, even for two rows.
    assert_plain(&canvas, (14, 204, 372, 8), PANEL);
    assert!(NOTE.1 + 2 + 2 * ui::font::SMALL.line <= 202, "two rows of the small face fit above the padding");
}
