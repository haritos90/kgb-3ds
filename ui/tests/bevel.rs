//! Raised faces and card rims, as each theme sets them.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::canvas::{Edges, mix};
use ui::palette::{DARK, Palette, Theme, ThemePalette};
use ui::screens::{BOTTOM, draw_bottom};

/// The log's middle control, its last, and the card above.
const CONTROL: Area = (131, 166, 58, 32);
const LAST: Area = (254, 166, 58, 32);
const CARD: Area = (8, 32, 304, 66);
/// The darker strip under every raised face.
const LOWER_EDGE: i32 = 2;
/// A control's key box, from the control's top.
const KEY_TOP: i32 = 16;
const KEY_HEIGHT: i32 = 11;

fn log(palette: &'static Palette) -> Canvas {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_palette(palette);
    draw_bottom(&mut canvas, &sample("log"));
    canvas
}

#[test]
fn a_rim_lights_the_top_and_left_and_shades_the_rest() {
    let (paper, fill, light, shade) = (0x101010, 0x404040, 0xF0F0F0, 0x000000);
    let mut canvas = Canvas::new(40, 30);
    canvas.clear(paper);
    canvas.round_rect(4, 4, 32, 22, 6, fill);
    canvas.rim(4, 4, 32, 22, 6, Edges { light, shade });
    let at = |x: i32, y: i32| canvas.pixel(x, y);
    assert_eq!((at(20, 4), at(4, 15)), (packed(light), packed(light)));
    assert_eq!((at(20, 25), at(35, 15)), (packed(shade), packed(shade)));
    // One pixel wide: the face and the paper stay.
    assert_eq!(
        (at(20, 5), at(5, 15), at(20, 24), at(34, 15)),
        (packed(fill), packed(fill), packed(fill), packed(fill))
    );
    assert_eq!(
        (at(4, 4), at(35, 25), at(20, 3), at(3, 15)),
        (packed(paper), packed(paper), packed(paper), packed(paper))
    );
}

#[test]
fn buttons_take_each_themes_bevel_and_none_where_it_is_nothing() {
    for theme in Theme::ALL {
        let palette = theme.palette();
        let canvas = log(palette);
        let (x, y, w, h) = CONTROL;
        let edge = |toward: u32| packed(mix(palette.button, toward, palette.bevel_share));
        let face_bottom = y + h - 1 - LOWER_EDGE;
        let (top, bottom) = (canvas.pixel(x + w / 2, y), canvas.pixel(x + w / 2, face_bottom));
        assert_eq!((top, bottom), (edge(palette.bevel_light), edge(palette.bevel_shade)), "{theme:?}");
        // Beside the pattern meeting the face's top middle.
        assert_eq!(canvas.pixel(x + w / 2 + 1, y + 1), packed(palette.button), "{theme:?}");
        if palette.bevel_share == 0 {
            assert_eq!((top, bottom), (packed(palette.button), packed(palette.button)), "{theme:?}");
        }
    }
    assert!(Theme::ALL.iter().any(|theme| theme.palette().bevel_share > 0));
}

#[test]
fn buttons_stand_on_a_lower_edge_in_their_faces_shade() {
    for theme in Theme::ALL {
        let palette = theme.palette();
        let canvas = log(palette);
        let (x, y, w, h) = CONTROL;
        let edge = packed(mix(palette.button, palette.bevel_shade, palette.lower_edge_share));
        let strip: Vec<u16> = (y + h - LOWER_EDGE..y + h).map(|row| canvas.pixel(x + w / 2, row)).collect();
        assert_eq!(strip, [edge; LOWER_EDGE as usize], "{theme:?}");
        assert!(palette.lower_edge_share > 0, "{theme:?}");
    }
}

#[test]
fn cards_take_each_themes_rim() {
    for theme in Theme::ALL {
        let palette = theme.palette();
        let canvas = log(palette);
        let (x, y, w, h) = CARD;
        let rim = [canvas.pixel(x + w / 2, y), canvas.pixel(x, y + h / 2), canvas.pixel(x + w / 2, y + h - 1)];
        assert_eq!(rim, [packed(palette.card_rim); 3], "{theme:?}");
        assert_eq!(canvas.pixel(x + w / 2, y + 1), packed(palette.panel), "{theme:?}");
    }
    assert!(Theme::ALL.iter().any(|theme| theme.palette().card_rim != theme.palette().panel));
}

/// A plain face's key box: its ink filled in.
fn key_mark(palette: &Palette) -> u32 {
    mix(palette.button, palette.button_text, palette.badge_share)
}

#[test]
fn control_keys_sit_in_a_box_filled_apart_from_the_face() {
    for theme in Theme::ALL {
        let palette = theme.palette();
        let canvas = log(palette);
        let (x, y, w, _) = CONTROL;
        let mark = packed(key_mark(palette));
        assert!(pixels(&canvas, (x, y + KEY_TOP, w, KEY_HEIGHT)).contains(&mark), "{theme:?}");
        assert_ne!(mark, packed(palette.button), "{theme:?}");
    }
}

#[test]
fn control_key_boxes_have_round_ends() {
    let canvas = log(&DARK);
    let (x, y, w, h) = CONTROL;
    let ring = packed(mix(key_mark(&DARK), DARK.button, DARK.key_rim_share));
    let is_ring = |column: i32| (y..y + h).filter(|row| canvas.pixel(column, *row) == ring).count();
    let left = (x..x + w).find(|column| is_ring(*column) > 0).unwrap();
    // Round ends: three straight rows; radius 3 kept seven.
    assert!(is_ring(left) <= 3, "{} straight rows", is_ring(left));
}

#[test]
fn labels_drop_a_shadow_in_their_faces_shade() {
    for theme in Theme::ALL {
        let palette = theme.palette();
        let canvas = log(palette);
        let (x, y, w, _) = LAST;
        let shadow = packed(mix(palette.button, palette.bevel_shade, palette.label_shadow_share));
        let label = pixels(&canvas, (x + 2, y + 2, w - 4, 13));
        assert!(label.contains(&shadow), "{theme:?}: no shadow under the label");
    }
}

#[test]
fn faces_carry_a_pattern_only_where_the_theme_gives_one() {
    for theme in Theme::ALL {
        let palette = theme.palette();
        let canvas = log(palette);
        let (x, y, w, _) = CONTROL;
        let line = packed(mix(palette.button, palette.bevel_shade, palette.pattern_share));
        // Two lines cross at the middle of the face's top.
        assert_eq!(canvas.pixel(x + w / 2, y + 1), line, "{theme:?}");
        assert_eq!(canvas.pixel(x + w / 2 - 1, y + 2), line, "{theme:?}");
        assert_eq!(canvas.pixel(x + w / 2 + 1, y + 2), line, "{theme:?}");
    }
    assert!(Theme::ALL.iter().any(|theme| theme.palette().pattern_share > 0));
}
