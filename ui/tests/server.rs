//! The first tab's top screen: card, tiles and values.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::canvas::record::{self, Clip, Drawn};
use ui::model::{Home, Top, TopScreen};
use ui::palette::{Theme, ThemePalette};
use ui::screens::{TOP, draw_top};

/// The state's line, the PIN's row, all under the card.
const STATE: Area = (30, 29, 180, 14);
const PIN_ROW: Area = (232, 49, 150, 18);
const UNDER_CARD: Area = (0, 104, 400, 112);
/// The devices tile, its rows' left and right ends.
const DEVICE_ROWS: (i32, i32) = (130, 172);
const DEVICE_ENDS: (i32, i32) = (16, 188);
/// The row of values, and its right end.
const VALUES: Area = (8, 184, 384, 30);
const VALUES_RIGHT: i32 = 392;

/// What `screen` draws in `theme`, and what it shortens.
fn drawn(screen: &TopScreen, theme: Theme) -> (Canvas, Vec<Clip>, Vec<Drawn>) {
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    canvas.set_palette(theme.palette());
    record::start();
    draw_top(&mut canvas, screen);
    let (clips, texts) = record::finish_with_texts();
    (canvas, clips, texts)
}

fn has(canvas: &Canvas, area: Area, color: u32) -> bool {
    pixels(canvas, area).contains(&packed(color))
}

/// Every state of the server's card, by its sample.
fn states() -> Vec<(&'static str, TopScreen)> {
    samples::tops().into_iter().filter(|(_, screen)| matches!(screen.body, Top::Home(_))).collect()
}

#[expect(clippy::panic, reason = "test helper fails the test")]
fn home(screen: &TopScreen) -> &Home {
    let Top::Home(home) = &screen.body else { panic!("not the first tab") };
    home
}

#[test]
fn waiting_for_wifi_warns_beside_the_dot_and_in_the_values_in_every_theme() {
    for theme in Theme::ALL {
        let colors = theme.palette();
        let warned = |name: &str| {
            let canvas = drawn(&sample_top(name), theme).0;
            (has(&canvas, STATE, colors.warning), has(&canvas, VALUES, colors.warning_band))
        };
        assert_eq!(warned("home-offline"), (true, true), "{theme:?}");
        assert_eq!(warned("home-off"), (false, false), "{theme:?}");
        assert_eq!(warned("home-sign-in"), (false, true), "{theme:?}");
        assert_eq!(warned("home"), (false, false), "{theme:?}");
    }
}

#[test]
fn a_pin_turned_off_moves_nothing_else() {
    let shown = top(&sample_top("home"));
    for name in ["home-nand-off", "home-pin-off", "home-both-off", "home-pins-ending", "home-no-pins-yet"] {
        assert_same(&shown, &top(&sample_top(name)), UNDER_CARD);
        assert_same(&shown, &top(&sample_top(name)), (0, 24, 226, 80));
    }
    assert_same(&shown, &top(&sample_top("home-nand-off")), PIN_ROW);
}

#[test]
fn both_pins_take_one_size_and_end_in_one_line() {
    let (_, _, texts) = drawn(&sample_top("home"), Theme::Dark);
    let pin = |digits: &str| texts.iter().find(|text| text.text == digits).unwrap();
    let (nand, page) = (pin("246 810"), pin("482 913"));
    assert!(std::ptr::eq(nand.face, page.face) && nand.y < page.y);
    assert_eq!(nand.x + nand.face.width(&nand.text), page.x + page.face.width(&page.text));
}

#[test]
fn the_tile_lists_three_devices_and_counts_them_all() {
    for (name, count) in [("home-one", 1), ("home-three", 3), ("home-five", 5)] {
        let screen = sample_top(name);
        let (_, _, texts) = drawn(&screen, Theme::Dark);
        let has = |wanted: &str| texts.iter().any(|text| text.text == wanted);
        assert!(has(&count.to_string()), "{name}");
        // A long name ends in a mark beside its amounts.
        let is_start = |text: &str, name: &str| text.strip_suffix('…').is_some_and(|start| name.starts_with(start));
        let is_listed = |name: &str| texts.iter().any(|text| text.text == name || is_start(&text.text, name));
        let listed = home(&screen).devices.iter().filter(|device| is_listed(&device.name)).count();
        assert_eq!(listed, count.min(3), "{name}");
    }
}

#[test]
fn the_widest_device_keeps_its_amounts_whole_and_clear_of_its_name() {
    let screen = sample_top("home-widest");
    let (_, clips, texts) = drawn(&screen, Theme::Dark);
    let is_row = |text: &&Drawn| (DEVICE_ROWS.0..DEVICE_ROWS.1 + 6).contains(&text.y) && text.x < DEVICE_ENDS.1;
    let mut rows: Vec<&Drawn> = texts.iter().filter(is_row).collect();
    rows.sort_by_key(|text| (text.y, text.x));
    assert_eq!(rows.len(), 6);
    for row in rows.chunks(2) {
        let amounts = &row[1].text;
        assert!(row[0].y == row[1].y && row[0].right < row[1].x && row[1].right <= DEVICE_ENDS.1, "{amounts}");
        assert!(!clips.iter().any(|clip| clip.shown == *amounts), "{amounts} is cut");
    }
}

#[test]
fn values_stay_whole_and_a_last_warning_fills_the_row() {
    for (name, screen) in states() {
        let (canvas, clips, _) = drawn(&screen, Theme::Dark);
        let (x, y, w, h) = VALUES;
        let cut: Vec<&Clip> = clips.iter().filter(|clip| (y..y + h).contains(&clip.top)).collect();
        assert!(cut.is_empty() || name == "home-widest", "{name}: {cut:?}");
        let edge = (x + w..TOP.0).any(|x| canvas.pixel(x, y + h / 2) != packed(BG));
        assert!(!edge, "{name}: past the row's end");
        if home(&screen).values.last().is_some_and(|plaque| plaque.is_warning) {
            assert_ne!(canvas.pixel(VALUES_RIGHT - 2, y + h / 2), packed(BG), "{name}");
        }
    }
}
