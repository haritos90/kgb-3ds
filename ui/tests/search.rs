//! A list's search: its chip, its control and its redraws.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::model::{BottomScreen, Hint, Key, TopScreen, Touch};
use ui::palette::{DARK, Palette};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_top, redraw_bottom, redraw_top};
use ui::{Canvas, Language};

/// A colour no theme has, for the chosen chip alone.
const TRACER: u32 = 0xFF00FF;
/// The rows a chip can take in the strip.
const CHIP_ROWS: (i32, i32) = (28, 46);
/// The widest a chip is.
const CHIP_MOST: i32 = 120;
/// The strip's end, 8 pixels in from the edge.
const STRIP_END: i32 = TOP.0 - 8;
/// A row inside the header.
const HEADER_ROW: i32 = 10;

fn traced() -> &'static Palette {
    Box::leak(Box::new(Palette { chosen: TRACER, ..DARK }))
}

/// A blank `size` screen in the tracing palette.
fn blank(size: (i32, i32)) -> Canvas {
    let mut canvas = Canvas::new(size.0, size.1);
    canvas.set_palette(traced());
    canvas.set_language(samples::texts::language());
    canvas
}

fn is_traced(pixel: u16) -> bool {
    let (red, green, blue) = (pixel >> 11, (pixel >> 5) & 63, pixel & 31);
    red >= 24 && blue >= 24 && green <= 16
}

/// The columns right of the pills where the chip shows.
fn chip_columns(name: &str) -> Vec<i32> {
    let mut canvas = blank(TOP);
    draw_top(&mut canvas, &sample_top(name));
    let is_chip = |x: &i32| (CHIP_ROWS.0..CHIP_ROWS.1).any(|y| is_traced(canvas.pixel(*x, y)));
    (200..TOP.0).filter(is_chip).collect()
}

#[test]
fn a_chip_ends_at_the_strip_and_takes_its_text_up_to_a_most() {
    for (name, is_long) in [
        ("titles-list-search", false),
        ("titles-list-search-long", true),
        ("browse-search", false),
        ("browse-search-long", true),
    ] {
        let shown = chip_columns(name);
        let (first, last) = (*shown.first().expect("a chip"), *shown.last().expect("a chip"));
        assert_eq!(last, STRIP_END - 1, "{name}");
        assert_eq!(shown.len() as i32, last - first + 1, "{name}: one piece");
        assert!(last - first < CHIP_MOST, "{name}: {} wide", last - first + 1);
        assert_eq!(last - first + 1 == CHIP_MOST, is_long, "{name}: only a long text fills the most");
    }
}

#[test]
fn a_search_leaves_no_chip_when_there_is_none() {
    for name in ["titles-list-games", "browse"] {
        assert!(chip_columns(name).is_empty(), "{name}");
    }
}

type Redraw<S> = fn(&mut Canvas, &S, &S) -> bool;
type Draw<S> = fn(&mut Canvas, &S);

/// Parts drawn from `shown` to `next` match a full draw.
#[track_caller]
fn redrawn<S>(shown: &S, next: &S, size: (i32, i32), redraw: Redraw<S>, draw: Draw<S>) {
    let mut canvas = blank(size);
    draw(&mut canvas, shown);
    if !redraw(&mut canvas, shown, next) {
        draw(&mut canvas, next);
    }
    let mut full = blank(size);
    draw(&mut full, next);
    assert!(canvas.pixels() == full.pixels(), "drawn in parts, it differs");
}

#[test]
fn a_changed_search_redraws_as_a_full_draw_does() {
    let pairs = [
        ("titles-list-games", "titles-list-search"),
        ("titles-list-search", "titles-list-search-long"),
        ("browse", "browse-search"),
    ];
    for (from, to) in pairs
        .into_iter()
        .chain([("browse-search", "browse-search-none"), ("titles-list-search", "titles-list-search-none")])
    {
        redrawn::<TopScreen>(&sample_top(from), &sample_top(to), TOP, redraw_top, draw_top);
        redrawn::<TopScreen>(&sample_top(to), &sample_top(from), TOP, redraw_top, draw_top);
    }
    let panels = [
        ("titles-panel-games", "titles-panel-search"),
        ("browse-panel", "browse-panel-search"),
        ("store-panel", "store-panel-search"),
        ("store-games-empty", "store-games-search-none"),
    ];
    for (from, to) in panels {
        redrawn::<BottomScreen>(&sample(from), &sample(to), BOTTOM, redraw_bottom, draw_bottom);
        redrawn::<BottomScreen>(&sample(to), &sample(from), BOTTOM, redraw_bottom, draw_bottom);
    }
}

/// The header's columns that answer a search.
fn control_columns(name: &str) -> Vec<i32> {
    let bottom_screen = sample(name);
    (0..BOTTOM.0).filter(|x| touch(&bottom_screen, *x, HEADER_ROW) == Some(Touch::Search)).collect()
}

#[test]
fn the_header_control_answers_a_search_at_the_right_edge_alone() {
    for name in [
        "titles-panel-search",
        "titles-panel-search-none",
        "browse-panel-search",
        "browse-panel",
        "store-panel-search",
        "store-games-card",
        "store-games-empty",
    ] {
        let columns = control_columns(name);
        let (first, last) = (*columns.first().expect("a control"), *columns.last().expect("a control"));
        assert_eq!(columns.len() as i32, last - first + 1, "{name}: one piece");
        assert!(first > 250 && last < BOTTOM.0, "{name}: {first} to {last}");
    }
}

#[test]
fn a_panel_with_no_view_has_no_search_control() {
    for name in ["chooser-folder", "card-storage"] {
        assert!(control_columns(name).is_empty(), "{name}");
    }
}

/// A tap reaches this far left of the face.
const FACE_REACH: i32 = 6;

#[test]
fn a_title_ends_before_the_control_in_every_language() {
    let control = *control_columns("titles-panel-search").first().expect("a control");
    let face = control + FACE_REACH;
    for language in Language::ALL {
        samples::texts::set_language(language);
        let mut canvas = blank(BOTTOM);
        draw_bottom(&mut canvas, &sample("titles-panel-search"));
        let is_inked = |x: i32| (4..24).any(|y| canvas.pixel(x, y) != canvas.pixel(x, 1));
        assert!((face..face + 28).any(is_inked), "{language:?}: the control is drawn");
        let last = (0..face).rev().find(|x| is_inked(*x)).expect("a title");
        assert!(last < face - 4, "{language:?}: the title runs to {last}, the control starts at {face}");
    }
    samples::texts::set_language(Language::DEFAULT);
}

/// Contiguous horizontal spans of `TRACER` inside `(y0..y1)`.
fn traced_runs(canvas: &Canvas, (x0, x1): (i32, i32), (y0, y1): (i32, i32)) -> Vec<(i32, i32)> {
    let mut runs = Vec::new();
    let mut start = None;
    for x in x0..x1 {
        let hit = (y0..y1).any(|y| is_traced(canvas.pixel(x, y)));
        match (hit, start) {
            (true, None) => start = Some(x),
            (false, Some(from)) => {
                runs.push((from, x - 1));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(from) = start {
        runs.push((from, x1 - 1));
    }
    runs
}

#[test]
fn chord_hints_render_as_one_pill_distinct_from_separate_tabs() {
    let mut screen = sample_top("browse");
    screen.hints = vec![Hint::chord(vec![Key::L, Key::R], "Search")];
    let shoulder = Box::leak(Box::new(Palette { bar_key: TRACER, key_rim_share: 0, ..DARK }));
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    canvas.set_palette(shoulder);
    canvas.set_language(Language::DEFAULT);
    draw_top(&mut canvas, &screen);
    let left = traced_runs(&canvas, (0, 200), (224, 238));
    let right = traced_runs(&canvas, (200, TOP.0), (224, 238));
    // Search is one merged pill; Tabs keeps two separate pills.
    assert_eq!(left.len(), 1, "Search chord must be one pill: {left:?}");
    assert_eq!(right.len(), 2, "Tabs must stay two separate pills: {right:?}");
    let merged_w = left[0].1 - left[0].0 + 1;
    let separate_w = right[1].1 - right[0].0 + 1;
    assert!(merged_w < separate_w, "merged {merged_w} must be narrower than separate {separate_w}");

    // X+Y Screenshot uses face-key colour in one merged pill.
    let mut shot_screen = screen.clone();
    shot_screen.screenshot = Some([Key::X, Key::Y]);
    let face = Box::leak(Box::new(Palette { face_key: TRACER, face_key_share: 255, key_rim_share: 0, ..DARK }));
    let mut shot_canvas = Canvas::new(TOP.0, TOP.1);
    shot_canvas.set_palette(face);
    shot_canvas.set_language(Language::DEFAULT);
    draw_top(&mut shot_canvas, &shot_screen);
    let shot_runs = traced_runs(&shot_canvas, (100, 320), (224, 238));
    assert_eq!(shot_runs.len(), 1, "X+Y Screenshot must be one face-key pill: {shot_runs:?}");

    // Closed-lid Music draws L, R, and merged L+R.
    let mut lid_canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    lid_canvas.set_palette(shoulder);
    lid_canvas.set_language(Language::DEFAULT);
    draw_bottom(&mut lid_canvas, &sample("music-playing"));
    let lid_runs = traced_runs(&lid_canvas, (0, BOTTOM.0), (110, 128));
    assert_eq!(lid_runs.len(), 3, "lid row must draw L, R, and one L+R pill: {lid_runs:?}");
    let l_w = lid_runs[0].1 - lid_runs[0].0 + 1;
    let lr_w = lid_runs[2].1 - lid_runs[2].0 + 1;
    assert!(lr_w > l_w && lr_w < 2 * l_w + 4, "L+R pill width {lr_w} vs single {l_w}");
}
