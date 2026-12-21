//! Activity's one list: headings, the cursor, cards and Options.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::canvas::record;
use ui::model::*;
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_top};

const CONTROLS_Y: i32 = 186;
/// Where the list chips were.
const CHIPS_Y: i32 = 152;
const LIST_TOP: i32 = 51;
const HEADING_HEIGHT: i32 = 15;
const ROW_HEIGHT: i32 = 27;

/// The texts a draw writes, in order.
fn texts(draw: impl FnOnce()) -> Vec<String> {
    record::start();
    draw();
    record::finish_with_texts().1.into_iter().map(|drawn| drawn.text).collect()
}

fn top_texts(name: &str) -> Vec<String> {
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    texts(|| draw_top(&mut canvas, &sample_top(name)))
}

fn bottom_texts(name: &str) -> Vec<String> {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    texts(|| draw_bottom(&mut canvas, &sample(name)))
}

#[test]
fn headings_name_their_section_and_count_its_rows() {
    let drawn = top_texts("activity-all");
    // A heading writes its count, then its name.
    for pair in [["1 item", "Active"], ["1 item", "Queued"], ["5 items", "Done"]] {
        assert!(drawn.windows(2).any(|two| two == pair), "{pair:?} in {drawn:?}");
    }
    let drawn = top_texts("activity-queued");
    assert!(drawn.windows(2).any(|two| two == ["2 items", "Active"]) && !drawn.contains(&"Done".into()));
    let drawn = top_texts("activity-done");
    assert!(drawn.windows(2).any(|two| two == ["5 items", "Done"]) && !drawn.contains(&"Active".into()));
}

/// Where line `at` starts, by the lines above it.
fn line_top(lines: &[JobLine], at: usize) -> i32 {
    let height = |line: &JobLine| if line.job().is_some() { ROW_HEIGHT } else { HEADING_HEIGHT };
    LIST_TOP + lines[..at].iter().map(height).sum::<i32>()
}

#[test]
fn the_cursor_rests_on_rows_past_their_headings() {
    let names = ["activity-row-running", "activity-row-queued", "activity-row-finished", "activity-row-failed"];
    for name in names.into_iter().chain(["activity-done-scrolled", "jobs-list-checks"]) {
        let top_screen = sample_top(name);
        let Top::Jobs(list) = &top_screen.body else { panic!("{name}: a list") };
        let at = list.rows.cursor.expect("a cursor");
        assert!(list.rows.rows[at].job().is_some(), "{name}: on a heading");
        let canvas = top(&top_screen);
        // Right of the pointer at the band's left end.
        let band: Vec<i32> = (LIST_TOP..TOP.1).filter(|y| canvas.pixel(5, *y) == packed(SELECTED)).collect();
        let y = line_top(&list.rows.rows, at);
        assert_eq!((band.first(), band.len()), (Some(&y), ROW_HEIGHT as usize), "{name}");
    }
}

#[test]
fn every_card_keeps_its_controls_in_place() {
    let names = ["activity-row-running", "activity-row-queued", "activity-row-finished", "activity-row-failed"];
    for name in names {
        let bottom_screen = sample(name);
        assert_eq!(
            sweep(&bottom_screen, CONTROLS_Y),
            [Key::Up, Key::Down, Key::X, Key::Select].map(Touch::Key),
            "{name}"
        );
        assert_eq!(sweep(&bottom_screen, CHIPS_Y), [], "{name}");
    }
    // Nothing runs: When done is drawn greyed and answers nothing.
    assert_eq!(sweep(&sample("activity-undo"), CONTROLS_Y), [Key::Up, Key::Down, Key::X].map(Touch::Key));
}

/// Every touch the Options answer, top to bottom, tabs aside.
fn answers(bottom_screen: &BottomScreen) -> Vec<Touch> {
    let found = (0..BOTTOM.1).flat_map(|y| sweep(bottom_screen, y)).filter(|touch| !matches!(touch, Touch::Tab(_)));
    found.fold(Vec::new(), |mut seen, touch| {
        if !seen.contains(&touch) {
            seen.push(touch);
        }
        seen
    })
}

#[test]
fn the_options_keep_five_cells_and_answer_where_they_apply() {
    let both = [Touch::Key(Key::B), Touch::Row(0), Touch::Row(1)];
    let cancel_all = [Touch::Key(Key::B), Touch::Row(1)];
    let undo = [Touch::Key(Key::B), Touch::Row(2), Touch::Row(3)];
    let install = [Touch::Key(Key::B), Touch::Row(4)];
    let expected: [(&str, &[Touch]); 7] = [
        ("activity-options-running", &both),
        ("activity-options-queued", &both),
        ("activity-options", &both),
        ("activity-options-finished", &cancel_all),
        ("activity-options-failed", &cancel_all),
        ("activity-undo-options", &undo),
        ("update-ready-options", &install),
    ];
    for (name, touches) in expected {
        assert_eq!(answers(&sample(name)), touches, "{name}");
        let drawn = bottom_texts(name);
        for label in ["Cancel", "Cancel all", "Undo", "Delete forever", "Install"] {
            assert!(drawn.contains(&label.into()), "{name}: {label} in {drawn:?}");
        }
    }
}
