//! The reader: the seam at every size, notes, touch.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::samples::notes::{self, FROM, releases, updated};
use support::samples::reader::text_rows;
use support::*;
use ui::Language;
use ui::canvas::record;
use ui::model::controls::screenshot;
use ui::model::*;
use ui::palette::{Theme, ThemePalette};
use ui::screens::{
    BOTTOM, NoteText, Point, Press, TOP, draw_bottom, draw_top, paragraphs, reader_bottom, reader_layout, reader_rows,
    reader_top, reader_window, redraw_bottom, redraw_top,
};
use ui::text::Text;

/// The middle of the column on the touch screen.
const MIDDLE: (i32, i32) = (160, 130);
const MEDIUM: ReaderSize = ReaderSize::Medium;

/// Where rows sit at `size`; they meet at the hinge.
fn areas(size: ReaderSize) -> (Area, Area) {
    let layout = reader_layout(size);
    let (above, below) = (layout.top_rows as i32 * layout.pitch, layout.bottom_rows as i32 * layout.pitch);
    ((60, TOP.1 - above, 280, above), (20, 0, 280, below))
}

/// Every version the app carries, laid out.
fn carried() -> Vec<ReaderRow> {
    let text = server::changes::unpack();
    notes::rows(&NoteText::new(paragraphs(&releases(&server::changes::sections(&text))), MEDIUM))
}

/// Draws the reader as the samples frame it.
struct Frames {
    top: TopScreen,
    bottom: BottomScreen,
    theme: Theme,
    size: ReaderSize,
}

impl Frames {
    fn new(theme: Theme, size: ReaderSize) -> Frames {
        Frames { top: sample_top("reader-notes-long"), bottom: sample("reader-notes-long"), theme, size }
    }

    fn top_screen(&self, rows: &[ReaderRow], offset: i32) -> TopScreen {
        let view = reader_top(rows.len(), offset, self.size, |i| rows[i].clone());
        TopScreen { body: Top::Reader(view), ..self.top.clone() }
    }

    fn bottom_screen(&self, rows: &[ReaderRow], offset: i32) -> BottomScreen {
        let view = reader_bottom(rows.len(), offset, self.size, |i| rows[i].clone());
        BottomScreen { body: Bottom::Reader(view), ..self.bottom.clone() }
    }

    fn top_at(&self, rows: &[ReaderRow], offset: i32) -> ui::Canvas {
        let mut canvas = ui::Canvas::new(TOP.0, TOP.1);
        canvas.set_palette(self.theme.palette());
        draw_top(&mut canvas, &self.top_screen(rows, offset));
        canvas
    }

    fn bottom_at(&self, rows: &[ReaderRow], offset: i32) -> ui::Canvas {
        let mut canvas = ui::Canvas::new(BOTTOM.0, BOTTOM.1);
        canvas.set_palette(self.theme.palette());
        draw_bottom(&mut canvas, &self.bottom_screen(rows, offset));
        canvas
    }
}

/// The first `h` pixel rows of `area`.
fn rows_of(canvas: &ui::Canvas, (x, y, w, _): Area, h: i32) -> Vec<u16> {
    pixels(canvas, (x, y, w, h))
}

/// Update notes padded for seam checks at every size.
fn seam_notes(size: ReaderSize) -> Vec<ReaderRow> {
    let mut rows = notes::rows(&updated("0.0.1", size));
    let long = notes::rows(&notes::long(size));
    rows.extend_from_slice(&long);
    rows.extend(long);
    rows
}

#[test]
fn the_touch_screen_shows_what_the_top_shows_one_screen_further_at_every_size() {
    for size in ReaderSize::ALL {
        seam_holds(&seam_notes(size), size);
        seam_holds(&text_rows(size, true), size);
        seam_holds(&samples::log::reader_rows(size), size);
    }
}

/// At many offsets the touch screen continues the top.
fn seam_holds(rows: &[ReaderRow], size: ReaderSize) {
    let ((top_area, bottom_area), window) = (areas(size), reader_window(size));
    let (above, height, pitch) = (top_area.3, top_area.3.min(bottom_area.3), window.pitch);
    let end = window.end(rows.len());
    assert!(end > 2 * above, "the column is long enough to test");
    // Every shift within two rows, then strides down.
    let (dark, light) = (Frames::new(Theme::Dark, size), Frames::new(Theme::Light, size));
    let near = (0..2 * pitch).map(|offset| (offset, &dark));
    let far = (2 * pitch..=end - above).step_by(41).map(|offset| (offset, &dark));
    let lit = (0..pitch).step_by(3).map(|offset| (offset, &light));
    for (offset, frames) in near.chain(far).chain(lit) {
        let below = frames.bottom_at(rows, offset);
        let further = frames.top_at(rows, offset + above);
        let shown = rows_of(&below, bottom_area, height);
        assert!(shown == rows_of(&further, top_area, height), "{size:?} {:?} at {offset}", frames.theme);
    }
}

#[test]
fn the_seam_splits_a_line_without_losing_or_repeating_it() {
    let rows = notes::rows(&notes::long(MEDIUM));
    let (top, bottom) = (sample_top("reader-notes-long-mid"), sample("reader-notes-long-mid"));
    let (Top::Reader(above), Bottom::Reader(below)) = (&top.body, &bottom.body) else { panic!() };
    let shift = above.offset % reader_window(MEDIUM).pitch;
    assert!(shift > 0, "a row straddles the seam");
    let split = above.rows.rows.last().unwrap();
    assert!(matches!(split, ReaderRow::First(_) | ReaderRow::More(_)), "text straddles: {split:?}");
    assert_eq!(below.rows.rows.first(), Some(split));
    assert_eq!(rows[below.rows.first], *split);
}

/// Every character of `text` has a glyph in `face`.
fn has_glyphs(face: Text, text: &str) -> bool {
    text.chars().all(|character| u32::from(face.face().glyph(character).ch) == u32::from(character))
}

#[test]
fn every_packed_line_draws_whole_at_every_size() {
    let rows = notes::rows(&updated("0.0.1", MEDIUM));
    for line in &rows {
        let is_drawable = match line {
            ReaderRow::Gap => true,
            ReaderRow::Title(text) => has_glyphs(Text::Title, text),
            ReaderRow::Change(text) | ReaderRow::Version(text) => has_glyphs(Text::Value, text),
            ReaderRow::Aside(text) => has_glyphs(Text::Caption, text),
            ReaderRow::First(text) | ReaderRow::More(text) | ReaderRow::Line(text) => {
                ReaderSize::ALL.iter().all(|size| has_glyphs(reader_layout(*size).text, text))
            }
            ReaderRow::Logged { time, text, .. } => {
                has_glyphs(Text::Caption, time)
                    && ReaderSize::ALL.iter().all(|size| has_glyphs(reader_layout(*size).text, text))
            }
        };
        assert!(is_drawable, "{line:?}");
    }
    // Views overlapping by a row show every row whole.
    for (language, size) in Language::ALL.into_iter().flat_map(|language| ReaderSize::ALL.map(|size| (language, size)))
    {
        samples::texts::set_language(language);
        let (rows, window) = (notes::rows(&updated("0.0.1", size)), reader_window(size));
        let (end, stride) = (window.end(rows.len()), (window.rows as i32 - 1) * window.pitch);
        let frames = Frames::new(Theme::Dark, size);
        for offset in (0..end).step_by(stride as usize).chain([end]) {
            record::start();
            frames.top_at(&rows, offset);
            frames.bottom_at(&rows, offset);
            let lost = record::finish();
            assert!(lost.is_empty(), "{language:?} {size:?} at {offset}: {lost:?}");
        }
    }
}

/// What either screen loses of `rows` at `size`.
fn lost(rows: &[ReaderRow], size: ReaderSize) -> Vec<record::Clip> {
    let frames = Frames::new(Theme::Dark, size);
    record::start();
    frames.top_at(rows, 0);
    frames.bottom_at(rows, 0);
    record::finish()
}

#[test]
fn a_note_whose_row_fills_its_column_draws_whole() {
    let note = "Keyboard: an update, a planned exit or power-off waits until a name or link being typed is done \
                or cancelled";
    for size in ReaderSize::ALL {
        let release = Release { version: "0.39.11", notes: &[note] };
        let rows = notes::rows(&NoteText::new(paragraphs(&[release]), size));
        assert!(lost(&rows, size).is_empty(), "{size:?}: {:?}", lost(&rows, size));
    }
}

#[test]
fn a_row_starting_left_of_its_pen_draws_whole() {
    let text = "jam and jelly\nїжак\nîle";
    for size in ReaderSize::ALL {
        let rows = reader_rows(text, size).into_iter();
        let rows: Vec<_> = rows.map(|row| ReaderRow::Line(text[row.start as usize..row.end as usize].into())).collect();
        assert!(lost(&rows, size).is_empty(), "{size:?}: {:?}", lost(&rows, size));
        // Scrolled, that ink moves along.
        let (frames, rows) = (Frames::new(Theme::Dark, size), [&rows[..]; 20].concat());
        for by in [3, 30] {
            let (mut above, mut below) = (frames.top_at(&rows, 0), frames.bottom_at(&rows, 0));
            let bottoms = (frames.bottom_screen(&rows, 0), frames.bottom_screen(&rows, by));
            assert!(redraw_top(&mut above, &frames.top_screen(&rows, 0), &frames.top_screen(&rows, by)));
            assert!(redraw_bottom(&mut below, &bottoms.0, &bottoms.1));
            assert!(above.pixels() == frames.top_at(&rows, by).pixels(), "top {size:?} by {by}");
            assert!(below.pixels() == frames.bottom_at(&rows, by).pixels(), "bottom {size:?} by {by}");
        }
    }
}

#[test]
fn after_an_update_the_versions_since_follow_the_head() {
    let rows = notes::rows(&updated(FROM, MEDIUM));
    assert!(matches!(&rows[0], ReaderRow::Title(title) if title.contains(server::VERSION)));
    assert!(matches!(&rows[1], ReaderRow::Change(change) if change.starts_with(FROM)));
    assert!(matches!(&rows[2], ReaderRow::Gap));
    assert!(matches!(&rows[3], ReaderRow::Version(version) if version == server::VERSION));
    let versions: Vec<&str> = rows
        .iter()
        .filter_map(|row| if let ReaderRow::Version(version) = row { Some(version.as_str()) } else { None })
        .collect();
    assert_eq!(versions.first(), Some(&server::VERSION));
    assert!(!versions.contains(&FROM) && versions.len() < carried().len());
}

fn at(x: i32, y: i32) -> Point {
    Point { x, y }
}

/// Each frame's action: the finger along `path`, then up.
fn run(bottom_screen: &BottomScreen, path: &[(i32, i32)]) -> Vec<Option<Touch>> {
    let mut press = Press::default();
    let frames = path.iter().map(|(x, y)| Some(at(*x, *y))).chain([None]);
    frames.map(|frame| press.follow(Some(bottom_screen), Language::DEFAULT.locale(), frame)).collect()
}

fn offsets(bottom_screen: &BottomScreen, path: &[(i32, i32)]) -> Vec<i32> {
    run(bottom_screen, path)
        .into_iter()
        .flatten()
        .map(|touch| if let Touch::Scroll(scroll) = touch { scroll } else { -1 })
        .collect()
}

#[test]
fn the_column_follows_a_finger_dragged_on_the_touch_screen() {
    let (x, y) = MIDDLE;
    let start = sample("reader-notes-long-mid");
    let Bottom::Reader(view) = &start.body else { panic!() };
    let from = view.offset;
    // Up moves the text up: later lines come into view.
    assert_eq!(offsets(&start, &[(x, y), (x, y - 20), (x, y - 50)]), [from + 20, from + 50]);
    assert_eq!(offsets(&start, &[(x, y), (x, y + 20), (x, y + 30), (x, y + 90)]), [from - 20, from - 30, 0]);
    // From edge to edge of the touch screen.
    assert_eq!(offsets(&start, &[(x, 20), (x, 2)]), [from + 18]);
    assert_eq!(offsets(&start, &[(x, 238), (x, 180)]), [from + 58]);
    assert_eq!(offsets(&start, &[(4, 220), (4, 150)]), [from + 70]);
    // At the end it holds.
    let end = sample("reader-notes-long-end");
    assert_eq!(offsets(&end, &[(x, y), (x, y - 40)]), []);
}

#[test]
fn a_flick_glides_on() {
    let (x, _) = MIDDLE;
    let bottom_screen = sample("reader-notes-long");
    let mut press = Press::default();
    for y in [200, 186, 172, 158, 144] {
        press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), Some(at(x, y)));
    }
    assert_eq!(press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), None), None);
    let glide: Vec<Touch> =
        std::iter::from_fn(|| press.follow(Some(&bottom_screen), Language::DEFAULT.locale(), None)).take(60).collect();
    assert!(
        glide.len() > 3 && glide.iter().all(|touch| matches!(touch, Touch::Scroll(scroll) if *scroll > 56)),
        "{glide:?}"
    );
}

#[test]
fn no_tap_answers_on_the_touch_screen() {
    for name in [
        "reader-notes-short",
        "reader-notes-long",
        "reader-notes-updated",
        "reader-text-start",
        "reader-text-end",
        "reader-log-mid",
    ] {
        let bottom_screen = sample(name);
        let taps = (0..BOTTOM.1).step_by(6).flat_map(|y| (0..BOTTOM.0).step_by(6).map(move |x| (x, y)));
        assert!(taps.clone().all(|(x, y)| touch(&bottom_screen, x, y).is_none()), "{name}");
        assert_eq!(run(&bottom_screen, &[(20, 14)]), [None, None], "{name}: no Back to tap");
    }
    let short = sample("reader-notes-short");
    assert!(run(&short, &[MIDDLE, (160, 60)]).iter().all(Option::is_none), "short notes do not scroll");
}

#[test]
fn the_top_screen_has_no_key_line_even_when_given_one() {
    let given = TopScreen {
        hints: vec![Hint::fixed(&[Key::B], "Back")],
        has_tabs: true,
        screenshot: Some(screenshot::X_Y),
        ..sample_top("reader-notes-long")
    };
    for top_screen in [sample_top("reader-notes-long"), given] {
        let canvas = top(&top_screen);
        // Beside the card the bottom rows stay bare.
        assert_plain(&canvas, (0, 222, 44, 18), BG);
        assert_plain(&canvas, (356, 222, 44, 18), BG);
    }
}

#[test]
fn the_card_runs_open_across_the_hinge() {
    for name in ["reader-notes-long", "reader-notes-short"] {
        let (above, below) = (top(&sample_top(name)), bottom(&sample(name)));
        // Square and filled to the edge at the hinge.
        assert_plain(&above, (48, 236, 4, 4), PANEL);
        assert_plain(&above, (349, 236, 3, 4), PANEL);
        // The touch screen's card runs past both its edges.
        for y in [0, 236] {
            assert_plain(&below, (8, y, 4, 4), PANEL);
            assert_plain(&below, (308, y, 4, 4), PANEL);
        }
        // It starts rounded under the status row.
        assert!(pixels(&above, (48, 24, 1, 1)) != [packed(PANEL)], "{name}");
    }
}

#[test]
fn after_an_update_the_touch_screen_has_no_back_control() {
    record::start();
    drop(bottom(&sample("reader-notes-updated")));
    let below: Vec<String> = record::finish_with_texts().1.into_iter().map(|text| text.text).collect();
    assert!(!below.iter().any(|text| text == "Back"), "{below:?}");
}

#[test]
fn a_scroll_moves_drawn_rows_and_matches_a_whole_draw() {
    for (theme, size) in [
        (Theme::Dark, MEDIUM),
        (Theme::Light, MEDIUM),
        (Theme::Dark, ReaderSize::Small),
        (Theme::Dark, ReaderSize::Large),
    ] {
        let (frames, rows) = (Frames::new(theme, size), notes::rows(&notes::long(size)));
        for (from, by) in [(0, 1), (0, 3), (40, 2), (55, -2), (70, -15), (100, 37), (137, -37), (60, 190)] {
            let to = from + by;
            let mut above = frames.top_at(&rows, from);
            let (before, after) = (frames.top_screen(&rows, from), frames.top_screen(&rows, to));
            let drawn = above.written();
            assert!(redraw_top(&mut above, &before, &after), "{theme:?} {size:?} {from} by {by}");
            assert!(above.pixels() == frames.top_at(&rows, to).pixels(), "top {theme:?} {size:?} {from} by {by}");
            let mut below = frames.bottom_at(&rows, from);
            let (before, after) = (frames.bottom_screen(&rows, from), frames.bottom_screen(&rows, to));
            assert!(redraw_bottom(&mut below, &before, &after), "{theme:?} {from} by {by}");
            assert!(below.pixels() == frames.bottom_at(&rows, to).pixels(), "bottom {theme:?} {from} by {by}");
            // A small step writes a fraction of a whole draw.
            if by.abs() < 4 {
                assert!(
                    (above.written() - drawn) * 3 < drawn,
                    "{from} by {by}: {} of {drawn}",
                    above.written() - drawn
                );
            }
        }
    }
}

#[test]
fn the_reader_of_a_text_drags_and_ends_with_why_it_stops() {
    let (x, y) = MIDDLE;
    let bottom_screen = sample("reader-text-mid");
    let Bottom::Reader(view) = &bottom_screen.body else { panic!() };
    assert_eq!(offsets(&bottom_screen, &[(x, y), (x, y - 30)]), [view.offset + 30]);
    let Bottom::Reader(end) = &sample("reader-text-end").body else { panic!() };
    let last = end.rows.rows.last().unwrap();
    assert_eq!(last, &ReaderRow::Aside("Only the first 256.0 KB is shown.".into()));
}
