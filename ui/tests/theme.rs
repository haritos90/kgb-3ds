//! Light and dark themes draw their own colours.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

#[path = "../../tools/tsv.rs"]
#[expect(dead_code, clippy::panic, clippy::print_stdout, reason = "build table helper")]
mod tsv;

#[path = "../themes.rs"]
#[expect(dead_code, reason = "the build scripts use the rest")]
mod themes;

use std::fs;
use std::path::Path;

use support::*;
use ui::Canvas;
use ui::palette::{DARK, LIGHT, Theme, ThemePalette};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_top};

#[test]
fn light_draws_the_light_background() {
    let mut top_canvas = Canvas::new(TOP.0, TOP.1);
    top_canvas.set_palette(Theme::Light.palette());
    draw_top(&mut top_canvas, &sample_top("home"));
    assert_plain(&top_canvas, (0, 0, 8, 18), LIGHT.bar);
    assert_eq!(top_canvas.pixel(399, 100), packed(LIGHT.surface));
    let mut bottom_canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    bottom_canvas.set_palette(Theme::Light.palette());
    draw_bottom(&mut bottom_canvas, &sample("home"));
    assert_eq!(bottom_canvas.pixel(0, 0), packed(LIGHT.surface));
}

#[test]
fn switching_back_gives_the_dark_result() {
    let bottom_screen = sample("settings");
    let dark = bottom(&bottom_screen);
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_palette(&LIGHT);
    draw_bottom(&mut canvas, &bottom_screen);
    assert_ne!(canvas.pixels(), dark.pixels());
    canvas.set_palette(Theme::Dark.palette());
    draw_bottom(&mut canvas, &bottom_screen);
    assert_eq!(canvas.pixels(), dark.pixels());
    assert_eq!(dark.pixel(0, 0), packed(DARK.surface));
}

#[test]
fn each_log_type_draws_in_its_own_colour_in_every_theme() {
    let model = sample_top("home-types");
    for palette in palettes() {
        let mut canvas = Canvas::new(TOP.0, TOP.1);
        canvas.set_palette(palette);
        draw_top(&mut canvas, &model);
        // One line of each kind, top to bottom.
        let inks = [palette.text, palette.success, palette.warning, palette.error];
        for row in 0..inks.len() {
            let area = (70, 100 + row as i32 * 13, 300, 12);
            for (other, ink) in inks.iter().enumerate() {
                let found = pixels(&canvas, area).contains(&packed(*ink));
                assert_eq!(found, other == row, "row {row} against colour {other}");
            }
        }
    }
}

/// Every shipped source of `ui`, joined.
fn sources() -> String {
    let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("src")];
    let mut code = String::new();
    while let Some(folder) = folders.pop() {
        for path in fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                folders.push(path);
            } else {
                code.push_str(&fs::read_to_string(path).unwrap());
            }
        }
    }
    code
}

#[test]
fn every_screen_role_in_the_table_is_drawn() {
    let code = sources();
    let is_read = |role: &str| {
        let read = format!(".{role}");
        let ends = |at: usize| {
            !code[at + read.len()..].starts_with(|character: char| character.is_alphanumeric() || character == '_')
        };
        code.match_indices(&read).any(|(at, _)| ends(at))
    };
    let table = themes::read("themes.tsv");
    let unread: Vec<&str> =
        table.on(themes::SCREEN).map(|row| row.role.as_str()).filter(|role| !is_read(role)).collect();
    assert!(unread.is_empty(), "roles no screen reads: {unread:?}");
}
