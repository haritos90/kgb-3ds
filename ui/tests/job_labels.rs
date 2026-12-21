//! Activity's kind labels take their job's colour.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::model::{Key, TopScreen};
use ui::palette::{Palette, Theme, ThemePalette};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_top};

/// A label's left edge, past its corners, before its word.
const FACE_X: i32 = 10;
/// The label's face, from a row's top.
const FACE_Y: i32 = 13;
/// The card's label on the touch screen.
const CARD_FACE: (i32, i32) = (20, 46);
/// First window's row tops: Upload, Download, Install, Waiting.
const FIRST: [i32; 4] = [66, 93, 120, 162];
/// Second window's row tops: Update, Scan, Check, Copy, Uninstall.
const SECOND: [i32; 5] = [66, 93, 120, 147, 174];
/// The row the first window selects.
const SELECTED: usize = 1;

fn drawn(screen: &TopScreen, palette: &'static Palette) -> Canvas {
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    canvas.set_palette(palette);
    canvas.set_language(samples::texts::language());
    draw_top(&mut canvas, screen);
    canvas
}

fn face(canvas: &Canvas, top: i32) -> u16 {
    canvas.pixel(FACE_X, top + FACE_Y)
}

/// The fills the first window's rows take.
fn first_fills(colors: &Palette) -> [u32; 4] {
    [colors.upload_job, colors.download_job, colors.install_job, colors.muted_text]
}

/// The fills the second window's rows take.
fn second_fills(colors: &Palette) -> [u32; 5] {
    [colors.update_job, colors.check_job, colors.check_job, colors.files_job, colors.warning]
}

#[test]
fn every_label_is_filled_with_its_kinds_colour_in_every_theme() {
    for theme in Theme::ALL {
        let colors = theme.palette();
        let (first, second) =
            (drawn(&sample_top("jobs-labels-first"), colors), drawn(&sample_top("jobs-labels-second"), colors));
        for (top, fill) in FIRST.into_iter().zip(first_fills(colors)) {
            assert_eq!(face(&first, top), packed(fill), "{theme:?} first window, row at {top}");
        }
        for (top, fill) in SECOND.into_iter().zip(second_fills(colors)) {
            assert_eq!(face(&second, top), packed(fill), "{theme:?} second window, row at {top}");
        }
    }
}

#[test]
fn a_lit_row_keeps_the_plain_face_and_the_rest_stay_filled() {
    for theme in Theme::ALL {
        let colors = theme.palette();
        let lit = TopScreen { held: Some(Key::A), ..sample_top("jobs-labels-first") };
        let canvas = drawn(&lit, colors);
        for (at, (top, fill)) in FIRST.into_iter().zip(first_fills(colors)).enumerate() {
            let expected = if at == SELECTED { colors.selected_tag } else { fill };
            assert_eq!(face(&canvas, top), packed(expected), "{theme:?} row at {top}");
        }
    }
}

#[test]
fn the_card_label_takes_the_same_fill() {
    for theme in Theme::ALL {
        let colors = theme.palette();
        let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
        canvas.set_palette(colors);
        canvas.set_language(samples::texts::language());
        draw_bottom(&mut canvas, &sample("jobs-labels-first"));
        assert_eq!(canvas.pixel(CARD_FACE.0, CARD_FACE.1), packed(colors.download_job), "{theme:?}");
        draw_bottom(&mut canvas, &sample("jobs-labels-second"));
        assert_eq!(canvas.pixel(CARD_FACE.0, CARD_FACE.1), packed(colors.check_job), "{theme:?}");
    }
}
