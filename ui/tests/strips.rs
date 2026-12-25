//! The Titles filters: a fixed room, cut pills, slides.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::font::{BOLD, FINE, LABEL, SMALL};
use ui::lang::Label;
use ui::model::{Bottom, BottomScreen, TitleFilter, TitleList, TitlePanel, Top, TopScreen};
use ui::palette::{DARK, Palette, Theme, ThemePalette};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_top, redraw_bottom, redraw_top, title_chips_rest, title_pills_rest};
use ui::{Canvas, Language};

const FILTERS: [&str; 7] = ["all", "3ds", "ds", "gba", "retro", "system", "homebrew"];
/// Counts as on a console, wide, none and widest.
const COUNTS: [[usize; 7]; 4] = [[186, 37, 15, 1, 0, 1, 32], [1240, 230, 15, 2, 40, 11, 999], [0; 7], [99_999; 7]];
/// Right a step at a time, back, then jumps.
const PATH: [usize; 18] = [0, 1, 2, 3, 4, 5, 6, 5, 4, 3, 2, 1, 0, 6, 0, 3, 6, 2];
/// Frames a slide is checked in, after the press's own.
const SLIDE_FRAMES: i32 = 4;
/// The strip ends 8 in; the total's slot 4 before.
const SLOT_LEFT: fn() -> i32 = || TOP.0 - 8 - SMALL.width("1,024.0 MB") - 4;
/// The pills start after the title and a mark's slot.
const ROOM_LEFT: fn() -> i32 = || 8 + 20 + BOLD.width("Titles") + 5 + 15;
const ROOM_RIGHT: fn() -> i32 = || SLOT_LEFT() - 15;
/// Pill rows, then a mark's top and side.
const PILL_TOP: i32 = 26;
const PILL_HEIGHT: i32 = 16;
const MARK_TOP: i32 = 29;
const MARK_SIDE: i32 = 10;
/// Chips run between two arrow keys, 4 apart.
const KEY_WIDTH: fn(&str) -> i32 = |arrow| (LABEL.width(arrow) + 6).max(14);
const CHIP_LEFT: fn() -> i32 = || 8 + KEY_WIDTH("←") + 4;
const CHIP_RIGHT: fn() -> i32 = || 8 + 304 - KEY_WIDTH("→") - 4;
/// The chips' top row and height.
const CHIP_TOP: i32 = 142;
const CHIP_HEIGHT: i32 = 20;
/// A colour no theme has, for the chosen chip alone.
const TRACER: u32 = 0xFF00FF;

/// Where a strip's chips show, and their rows.
#[derive(Clone, Copy)]
struct Room {
    left: i32,
    right: i32,
    top: i32,
    height: i32,
}

fn pill_room() -> Room {
    Room { left: ROOM_LEFT(), right: ROOM_RIGHT(), top: PILL_TOP, height: PILL_HEIGHT }
}

fn chip_room() -> Room {
    Room { left: CHIP_LEFT(), right: CHIP_RIGHT(), top: CHIP_TOP, height: CHIP_HEIGHT }
}

const PILLS: [Label; 7] = [
    Label::PillAll,
    Label::PillGames,
    Label::PillDsGames,
    Label::PillGbaGames,
    Label::PillRetroGames,
    Label::PillSystem,
    Label::PillHomebrew,
];
const CHIPS: [Label; 7] = [
    Label::ChipAll,
    Label::ChipGames,
    Label::ChipDsGames,
    Label::ChipGbaGames,
    Label::ChipRetroGames,
    Label::ChipSystem,
    Label::ChipHomebrew,
];

/// A filter pill's whole width: its count and padding.
fn pill_width(language: Language, filter: TitleFilter, counts: &[usize; 7]) -> i32 {
    let at = filter.index();
    FINE.width(&language.fill(PILLS[at], &[&language.marks().count(counts[at] as u64)])) + 12
}

/// A chip's whole width: label in the wider face, padding.
fn chip_width(language: Language, filter: TitleFilter) -> i32 {
    let label = language.text(CHIPS[filter.index()]);
    SMALL.width(label).max(LABEL.width(label)) + 16
}

#[expect(clippy::panic, reason = "test helper fails the test")]
fn titles(top_screen: &mut TopScreen) -> &mut TitleList {
    let Top::Titles(list) = &mut top_screen.body else { panic!("not Titles") };
    list
}

#[expect(clippy::panic, reason = "test helper fails the test")]
fn panel(bottom_screen: &mut BottomScreen) -> &mut TitlePanel {
    let Bottom::TitlePanel(panel) = &mut bottom_screen.body else { panic!("not a card") };
    panel
}

/// A blank screen `size` big in `palette`.
fn blank(size: (i32, i32), palette: &'static Palette) -> Canvas {
    let mut canvas = Canvas::new(size.0, size.1);
    canvas.set_palette(palette);
    canvas.set_language(samples::texts::language());
    canvas
}

fn top_in(top_screen: &TopScreen, palette: &'static Palette) -> Canvas {
    let mut canvas = blank(TOP, palette);
    draw_top(&mut canvas, top_screen);
    canvas
}

fn bottom_in(bottom_screen: &BottomScreen, palette: &'static Palette) -> Canvas {
    let mut canvas = blank(BOTTOM, palette);
    draw_bottom(&mut canvas, bottom_screen);
    canvas
}

/// `palette` with the chosen chip in `TRACER`.
fn traced(palette: &Palette) -> &'static Palette {
    Box::leak(Box::new(Palette { chosen: TRACER, ..*palette }))
}

/// Mostly `TRACER`: red and blue high, green low.
fn is_traced(pixel: u16) -> bool {
    let (red, green, blue) = (pixel >> 11, (pixel >> 5) & 63, pixel & 31);
    red >= 24 && blue >= 24 && green <= 16
}

/// Drawn in `traced`, the chosen chip shows all `width` columns.
#[track_caller]
fn assert_whole(canvas: &Canvas, room: Room, width: i32, what: &str) {
    let is_chip = |x: &i32| (room.top..room.top + room.height).any(|y| is_traced(canvas.pixel(*x, y)));
    let shown: Vec<i32> = (room.left..room.right).filter(is_chip).collect();
    let (left, right) = (*shown.first().expect("a chosen chip"), *shown.last().expect("a chosen chip"));
    assert_eq!((right - left + 1, shown.len() as i32), (width, width), "{what}: chosen from {left} to {right}");
}

/// Whether a mark shows before and after the pills.
fn marks(canvas: &Canvas, bar: u32) -> (bool, bool) {
    let shows = |x: i32| pixels(canvas, (x, MARK_TOP, MARK_SIDE, MARK_SIDE)).iter().any(|pixel| *pixel != packed(bar));
    (shows(ROOM_LEFT() - 15), shows(ROOM_RIGHT() + 5))
}

/// A screen's partial redraw and its full draw.
struct Drawing<S> {
    redraw: fn(&mut Canvas, &S, &S) -> bool,
    draw: fn(&mut Canvas, &S),
}

const TOP_DRAWING: Drawing<TopScreen> = Drawing { redraw: redraw_top, draw: draw_top };
const BOTTOM_DRAWING: Drawing<BottomScreen> = Drawing { redraw: redraw_bottom, draw: draw_bottom };

/// Takes `canvas` to `next`; true when drawn in parts.
#[track_caller]
fn redrawn<S>(canvas: &mut Canvas, (shown, next): (&S, &S), drawing: &Drawing<S>, what: &str) -> bool {
    let is_part = (drawing.redraw)(canvas, shown, next);
    if !is_part {
        (drawing.draw)(canvas, next);
    }
    let mut full = blank((canvas.w, canvas.h), canvas.palette);
    (drawing.draw)(&mut full, next);
    assert!(canvas.pixels() == full.pixels(), "{what}: drawn in parts, it differs");
    is_part
}

/// The press's frame, then a slide's frames, `from` to `to`.
fn slide(from: i32, to: i32) -> impl Iterator<Item = i32> {
    (0..=SLIDE_FRAMES).map(move |step| from + (to - from) * step / SLIDE_FRAMES)
}

#[test]
fn the_pills_keep_their_room_whatever_the_total() {
    for filter in FILTERS {
        let short = top(&sample_top(&format!("titles-strip-{filter}-short")));
        let long = top(&sample_top(&format!("titles-strip-{filter}-long")));
        assert_same(&short, &long, (0, 20, SLOT_LEFT(), 28));
        assert_ne!(pixels(&short, (SLOT_LEFT(), 20, 64, 28)), pixels(&long, (SLOT_LEFT(), 20, 64, 28)), "{filter}");
    }
}

#[test]
fn the_pill_in_use_rests_whole_wherever_the_row_was() {
    let language = samples::texts::language();
    let mut top_screen = sample_top("titles-strip-all-long");
    for theme in Theme::ALL {
        let (palette, traced) = (theme.palette(), traced(theme.palette()));
        for counts in COUNTS {
            let end = title_pills_rest(language.locale(), &counts, TitleFilter::Homebrew, ("", ""), 0);
            let mut shift = 0;
            for at in PATH {
                let filter = TitleFilter::ALL[at];
                shift = title_pills_rest(language.locale(), &counts, filter, ("", ""), shift);
                let list = titles(&mut top_screen);
                (list.counts, list.filter, list.shift) = (counts, filter, shift);
                let what = format!("{theme:?} {counts:?} {filter:?} at {shift}");
                let width = pill_width(language, filter, &counts);
                assert_whole(&top_in(&top_screen, traced), pill_room(), width, &what);
                // Marks say where more pills lie.
                assert_eq!(marks(&top_in(&top_screen, palette), palette.bar), (shift > 0, shift < end), "{what}");
            }
        }
    }
}

#[test]
fn a_long_note_stands_whole_and_the_pills_beside_it() {
    let language = samples::texts::language();
    let mut top_screen = sample_top("titles-list-nand-unread");
    let note = language.text(Label::TitlesNandUnread);
    let width = SMALL.width(note);
    let right = TOP.0 - 8 - width - 4 - 15;
    for filter in TitleFilter::ALL {
        let shift = title_pills_rest(language.locale(), &COUNTS[1], filter, ("", note), 0);
        let list = titles(&mut top_screen);
        assert_eq!(list.summary, note);
        (list.counts, list.filter, list.shift) = (COUNTS[1], filter, shift);
        let canvas = top_in(&top_screen, traced(&DARK));
        assert_whole(
            &canvas,
            Room { right, ..pill_room() },
            pill_width(language, filter, &COUNTS[1]),
            &format!("{filter:?}"),
        );
        // Its first letter shows where the whole text begins.
        let first = pixels(&canvas, (TOP.0 - 8 - width, 20, 6, 28));
        assert!(first.iter().any(|pixel| *pixel != packed(DARK.bar)), "{filter:?}: the note is cut");
    }
}

#[test]
fn the_chip_in_use_rests_whole_wherever_the_row_was() {
    assert!((0..TitleFilter::ALL.len()).all(|at| PATH.contains(&at)), "the path visits every filter");
    let language = samples::texts::language();
    let mut bottom_screen = sample("titles-chips-all");
    for theme in Theme::ALL {
        let traced = traced(theme.palette());
        let mut shift = 0;
        for at in PATH {
            let filter = TitleFilter::ALL[at];
            shift = title_chips_rest(language, filter, shift);
            let shown = panel(&mut bottom_screen);
            (shown.filter, shown.shift) = (filter, shift);
            let what = format!("{theme:?} {filter:?} at {shift}");
            assert_whole(&bottom_in(&bottom_screen, traced), chip_room(), chip_width(language, filter), &what);
        }
    }
}

#[test]
fn a_whole_pill_leaves_the_row_where_it_is() {
    let language = samples::texts::language();
    let counts = [1240, 230, 15, 2, 40, 11, 999];
    let last = title_pills_rest(language.locale(), &counts, TitleFilter::Homebrew, ("", ""), 0);
    assert!(last > 0, "the row slides to its last pill");
    assert_eq!(title_pills_rest(language.locale(), &counts, TitleFilter::System, ("", ""), last), last);
    assert_eq!(title_pills_rest(language.locale(), &counts, TitleFilter::All, ("", ""), last), 0);
}

#[test]
fn every_strip_sample_shows_its_pill_whole() {
    let (language, traced) = (samples::texts::language(), traced(&DARK));
    for (name, filter) in FILTERS.into_iter().zip(TitleFilter::ALL) {
        for total in ["short", "long"] {
            let sample_name = format!("titles-strip-{name}-{total}");
            let width = pill_width(language, filter, &COUNTS[1]);
            assert_whole(&top_in(&sample_top(&sample_name), traced), pill_room(), width, &sample_name);
        }
        let sample_name = format!("titles-chips-{name}");
        let width = chip_width(language, filter);
        assert_whole(&bottom_in(&sample(&sample_name), traced), chip_room(), width, &sample_name);
    }
}

#[test]
fn a_slide_draws_the_strip_alone() {
    let shown = sample_top("titles-strip-homebrew-long");
    let mut next = shown.clone();
    titles(&mut next).shift -= 9;
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    draw_top(&mut canvas, &shown);
    assert!(redraw_top(&mut canvas, &shown, &next));
    let mut full = Canvas::new(TOP.0, TOP.1);
    draw_top(&mut full, &next);
    assert!(canvas.pixels() == full.pixels(), "the strip drawn alone differs");
}

#[test]
fn a_slide_draws_the_chips_alone() {
    let shown = sample("titles-chips-homebrew");
    let mut next: BottomScreen = shown.clone();
    panel(&mut next).shift -= 9;
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    draw_bottom(&mut canvas, &shown);
    assert!(redraw_bottom(&mut canvas, &shown, &next));
    let mut full = Canvas::new(BOTTOM.0, BOTTOM.1);
    draw_bottom(&mut full, &next);
    assert!(canvas.pixels() == full.pixels(), "the chips drawn alone differ");
}

#[test]
fn clearing_search_mid_slide_redraws_the_header_too() {
    let mut shown = sample("titles-chips-homebrew");
    panel(&mut shown).is_searched = true;
    let mut next = shown.clone();
    let card = panel(&mut next);
    card.is_searched = false;
    card.shift -= 9;
    let mut canvas = bottom_in(&shown, &DARK);
    let is_part = redrawn(&mut canvas, (&shown, &next), &BOTTOM_DRAWING, "clear search mid-slide");
    assert!(!is_part, "a search change draws the bottom whole");
}

#[test]
fn every_frame_of_a_slide_drawn_in_parts_equals_a_full_draw() {
    let language = samples::texts::language();
    let counts = COUNTS[0];
    for theme in Theme::ALL {
        let palette = theme.palette();
        let (mut top_screen, mut bottom_screen) = (sample_top("titles-strip-all-long"), sample("titles-chips-all"));
        titles(&mut top_screen).counts = counts;
        let (mut top_canvas, mut bottom_canvas) = (top_in(&top_screen, palette), bottom_in(&bottom_screen, palette));
        let (mut pills, mut chips) = (0, 0);
        for at in PATH {
            let filter = TitleFilter::ALL[at];
            let pills_to = title_pills_rest(language.locale(), &counts, filter, ("", ""), pills);
            let chips_to = title_chips_rest(language, filter, chips);
            for (frame, (pills_at, chips_at)) in slide(pills, pills_to).zip(slide(chips, chips_to)).enumerate() {
                let what = format!("{theme:?} {filter:?} frame {frame}");
                let mut next = top_screen.clone();
                let list = titles(&mut next);
                (list.filter, list.shift) = (filter, pills_at);
                let is_part = redrawn(&mut top_canvas, (&top_screen, &next), &TOP_DRAWING, &what);
                assert!(is_part || frame == 0, "{what}: a slide's frame draws the top whole");
                top_screen = next;
                let mut next = bottom_screen.clone();
                let card = panel(&mut next);
                (card.filter, card.shift) = (filter, chips_at);
                let is_part = redrawn(&mut bottom_canvas, (&bottom_screen, &next), &BOTTOM_DRAWING, &what);
                assert!(is_part || frame == 0, "{what}: a slide's frame draws the bottom whole");
                bottom_screen = next;
            }
            (pills, chips) = (pills_to, chips_to);
        }
    }
}
