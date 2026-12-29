//! A key held alone lights what it acts through.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::canvas::mix;
use ui::model::controls::screenshot;
use ui::model::{BottomScreen, Held, Key, TopScreen};
use ui::palette::{Palette, Theme, ThemePalette};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_top, redraw_bottom, redraw_top};

/// The top screen's key line, which never lights.
const KEY_LINE: Area = (0, 222, 400, 18);
/// Every key whose lone press lights.
const WATCHED: [Key; 8] = [Key::A, Key::B, Key::X, Key::Y, Key::L, Key::R, Key::Start, Key::Select];
/// The D-pad, lit through its hold.
const PAD: [Key; 4] = [Key::Up, Key::Down, Key::Left, Key::Right];
/// Files: the cursor's row, and the panel's Install and Options.
const FILE_ROW: Area = (0, 151, 400, 20);
const INSTALL: Area = (253, 166, 58, 32);
const OPTIONS: Area = (253, 131, 58, 32);
/// The header's Back button.
const BACK: Area = (10, 3, 44, 22);
/// Files' arrows: Up, Down, Page ← and Page →.
const FILE_ARROWS: [Area; 4] = [(70, 131, 58, 32), (70, 166, 58, 32), (9, 166, 58, 32), (131, 166, 58, 32)];
/// The arrows round the Titles filter chips.
const CHIP_LEFT: Area = (8, 145, 17, 14);
const CHIP_RIGHT: Area = (295, 145, 17, 14);
/// The first tab's Stop, Options and When done.
const STOP: Area = (8, 3, 47, 28);
const JOB_OPTIONS: Area = (8, 168, 64, 28);
const WHEN_DONE: Area = (78, 168, 86, 28);
/// The editor's `j` key on the letters page.
const J_KEY: Area = (210, 80, 28, 36);
/// The tabs: Home, Titles, Files, Music, Homebrew, Store, System.
const TABS: [Area; 7] = [
    (0, 202, 46, 38),
    (46, 202, 46, 38),
    (92, 202, 46, 38),
    (138, 202, 46, 38),
    (184, 202, 46, 38),
    (230, 202, 45, 38),
    (275, 202, 45, 38),
];

/// A held sample, and where each screen may change.
struct Lit {
    name: &'static str,
    top: &'static [Area],
    bottom: &'static [Area],
}

const LIT: [Lit; 32] = [
    Lit { name: "browse-held-a", top: &[FILE_ROW], bottom: &[INSTALL] },
    Lit { name: "browse-held-b", top: &[], bottom: &[BACK] },
    Lit { name: "browse-held-x", top: &[], bottom: &[OPTIONS] },
    Lit { name: "system-held-a", top: &[], bottom: &[(6, 32, 308, 26)] },
    Lit { name: "settings-held-a", top: &[], bottom: &[(6, 172, 296, 26)] },
    Lit { name: "settings-date-list-held-a", top: &[], bottom: &[(22, 139, 276, 20)] },
    // Options over the list: the cell lights, not the row.
    Lit { name: "browse-actions-held-a", top: &[], bottom: &[(8, 32, 150, 19)] },
    // Under the question, the page's Back stays as it was.
    Lit { name: "browse-actions-one-held-b", top: &[], bottom: &[(30, 146, 126, 34)] },
    Lit { name: "home-held-b", top: &[], bottom: &[STOP] },
    // L and R light the tab they open.
    Lit { name: "browse-held-r", top: &[], bottom: &[TABS[3]] },
    Lit { name: "settings-held-l", top: &[], bottom: &[TABS[5]] },
    Lit { name: "store-held-l", top: &[], bottom: &[TABS[3]] },
    Lit { name: "store-held-r", top: &[], bottom: &[TABS[5]] },
    Lit { name: "home-touched-homebrew", top: &[], bottom: &[TABS[4]] },
    Lit { name: "home-touched-store", top: &[], bottom: &[TABS[5]] },
    Lit { name: "home-held-l", top: &[], bottom: &[TABS[6]] },
    Lit { name: "home-held-r", top: &[], bottom: &[TABS[1]] },
    Lit { name: "home-touched-titles", top: &[], bottom: &[TABS[1]] },
    Lit { name: "titles-flow-held-l", top: &[], bottom: &[TABS[0]] },
    Lit { name: "setup-lid-held-y", top: &[], bottom: &[(8, 153, 304, 28)] },
    // The D-pad lights its buttons; rows above stay dark.
    Lit { name: "browse-held-up", top: &[], bottom: &[FILE_ARROWS[0]] },
    Lit { name: "browse-held-down", top: &[], bottom: &[FILE_ARROWS[1]] },
    Lit { name: "browse-held-left", top: &[], bottom: &[FILE_ARROWS[2]] },
    Lit { name: "browse-held-right", top: &[], bottom: &[FILE_ARROWS[3]] },
    Lit { name: "titles-panel-held-left", top: &[], bottom: &[CHIP_LEFT] },
    Lit { name: "titles-panel-held-right", top: &[], bottom: &[CHIP_RIGHT] },
    // The open job's row stays dark; its button lights.
    Lit { name: "home-installing-held-a", top: &[], bottom: &[JOB_OPTIONS] },
    Lit { name: "home-touched-when-done", top: &[], bottom: &[WHEN_DONE] },
    // In vim's Normal it lights the letter of its move.
    Lit { name: "editor-vim-held-down", top: &[], bottom: &[J_KEY] },
    // In Insert the letters type, so nothing lights.
    Lit { name: "editor-vim-insert-held-left", top: &[], bottom: &[] },
    // The current field's arrow alone: the pad steps it.
    Lit { name: "clocks-offset-held-up", top: &[], bottom: &[(116, 46, 40, 16)] },
    // A picture of both screens covers them; nothing lights.
    Lit { name: "picture-screens-held-y", top: &[], bottom: &[] },
];

fn is_inside((x, y): (i32, i32), areas: &[Area]) -> bool {
    areas.iter().any(|(left, top, w, h)| x >= *left && y >= *top && x < left + w && y < top + h)
}

/// Pixels of the canvas in `area` drawn exactly `color`.
fn count(canvas: &Canvas, area: Area, color: u32) -> usize {
    pixels(canvas, area).into_iter().filter(|pixel| *pixel == packed(color)).count()
}

/// Changes from `plain` lie in `areas`, each one lit.
#[track_caller]
fn assert_lit(plain: &Canvas, lit: &Canvas, areas: &[Area], colors: &Palette) {
    let outside = (0..plain.h).flat_map(|y| (0..plain.w).map(move |x| (x, y))).filter(|at| !is_inside(*at, areas));
    let strays: Vec<(i32, i32)> = outside.filter(|(x, y)| plain.pixel(*x, *y) != lit.pixel(*x, *y)).collect();
    assert!(strays.is_empty(), "changed outside {areas:?}: {:?}", &strays[..strays.len().min(4)]);
    for area in areas {
        assert!(count(lit, *area, colors.warning) > count(plain, *area, colors.warning), "{area:?} is not lit");
    }
}

fn drawn_top(screen: &TopScreen, theme: Theme) -> Canvas {
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    canvas.set_palette(theme.palette());
    draw_top(&mut canvas, screen);
    canvas
}

fn drawn_bottom(screen: &BottomScreen, theme: Theme) -> Canvas {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_palette(theme.palette());
    draw_bottom(&mut canvas, screen);
    canvas
}

#[test]
fn a_held_key_lights_what_it_acts_through_and_nothing_else() {
    for theme in Theme::ALL {
        for lit in &LIT {
            let (top, bottom) = (sample_top(lit.name), sample(lit.name));
            let plain_top = TopScreen { held: None, ..top.clone() };
            let plain_bottom = BottomScreen { held: None, ..bottom.clone() };
            let colors = theme.palette();
            assert_lit(&drawn_top(&plain_top, theme), &drawn_top(&top, theme), lit.top, colors);
            assert_lit(&drawn_bottom(&plain_bottom, theme), &drawn_bottom(&bottom, theme), lit.bottom, colors);
        }
    }
}

#[test]
fn a_lit_row_takes_the_ink_paired_with_the_warning() {
    for theme in Theme::ALL {
        let colors = theme.palette();
        let files = drawn_top(&sample_top("browse-held-a"), theme);
        let settings = drawn_bottom(&sample("settings-held-a"), theme);
        // The row's name, left of the pill keeping its inks.
        for (canvas, row) in [(&files, FILE_ROW), (&settings, (6, 172, 150, 26))] {
            assert!(count(canvas, row, colors.on_warning) > 0, "{theme:?}: no text in the paired ink");
            assert_eq!(count(canvas, row, colors.text), 0, "{theme:?}: text keeps its plain ink");
        }
    }
}

#[test]
fn a_lit_face_takes_its_edge_and_shadow_from_the_lit_colours() {
    // The first tab's Stop, lit by B.
    let (x, y, w, h) = STOP;
    for theme in Theme::ALL {
        let colors = theme.palette();
        let canvas = drawn_bottom(&sample("home-held-b"), theme);
        let edge = packed(mix(colors.warning, colors.bevel_shade, colors.lower_edge_share));
        assert_eq!((canvas.pixel(x + w / 2, y + h - 1), canvas.pixel(x + w / 2, y + h - 2)), (edge, edge), "{theme:?}");
        // Beside its key's box, off the dots of Balatro's face.
        assert_eq!(canvas.pixel(x + 7, y + h - 4), packed(colors.warning), "{theme:?}");
        let install = drawn_bottom(&sample("browse-held-a"), theme);
        let shadow = packed(mix(colors.warning, colors.bevel_shade, colors.label_shadow_share));
        assert!(pixels(&install, INSTALL).contains(&shadow), "{theme:?}: no lit shadow");
    }
}

#[test]
fn the_key_line_never_lights() {
    let shot = TopScreen { screenshot: Some(screenshot::X_Y), ..sample_top("browse") };
    for screen in LIT.iter().map(|lit| sample_top(lit.name)).chain([shot]) {
        let plain = pixels(&top(&TopScreen { held: None, ..screen.clone() }), KEY_LINE);
        for key in WATCHED.into_iter().chain(PAD) {
            let held = pixels(&top(&TopScreen { held: Some(key), ..screen.clone() }), KEY_LINE);
            assert!(plain == held, "{key:?} lit the key line");
        }
    }
}

/// Draws `shown`, then `next` in parts: the pixels drawn.
fn redrawn_top(shown: &TopScreen, next: &TopScreen) -> (Canvas, u64) {
    let mut canvas = Canvas::new(TOP.0, TOP.1);
    draw_top(&mut canvas, shown);
    let before = canvas.written();
    assert!(redraw_top(&mut canvas, shown, next), "a light alone draws in parts");
    let written = canvas.written() - before;
    (canvas, written)
}

fn redrawn_bottom(shown: &BottomScreen, next: &BottomScreen) -> (Canvas, u64) {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    draw_bottom(&mut canvas, shown);
    let before = canvas.written();
    assert!(redraw_bottom(&mut canvas, shown, next), "a light alone draws in parts");
    let written = canvas.written() - before;
    (canvas, written)
}

#[test]
fn lighting_and_letting_go_redraw_only_the_lit_parts() {
    for lit in &LIT {
        let (top, bottom) = (sample_top(lit.name), sample(lit.name));
        let plain_top = TopScreen { held: None, ..top.clone() };
        let plain_bottom = BottomScreen { held: None, ..bottom.clone() };
        for (shown, next) in [(&plain_top, &top), (&top, &plain_top)] {
            let (canvas, written) = redrawn_top(shown, next);
            let full = drawn_top(next, Theme::DEFAULT);
            assert!(canvas.pixels() == full.pixels(), "{}: parts differ from a full draw", lit.name);
            assert!(written < full.written(), "{}: {written} of {} pixels", lit.name, full.written());
        }
        for (shown, next) in [(&plain_bottom, &bottom), (&bottom, &plain_bottom)] {
            let (canvas, written) = redrawn_bottom(shown, next);
            let full = drawn_bottom(next, Theme::DEFAULT);
            assert!(canvas.pixels() == full.pixels(), "{}: parts differ from a full draw", lit.name);
            assert!(written < full.written(), "{}: {written} of {} pixels", lit.name, full.written());
        }
    }
}

/// `next` over `shown` as the loop draws it.
fn stepped(shown: &BottomScreen, next: &BottomScreen, theme: Theme) -> Canvas {
    let mut canvas = drawn_bottom(shown, theme);
    if !redraw_bottom(&mut canvas, shown, next) {
        draw_bottom(&mut canvas, next);
    }
    canvas
}

#[test]
fn a_dpad_step_while_held_keeps_its_arrow_lit() {
    // A repeat steps while the key stays down.
    let steps = [("titles-chips-all", "titles-chips-3ds", Key::Right, CHIP_RIGHT)];
    for theme in Theme::ALL {
        for (from, to, key, area) in steps {
            let (shown, next) = (sample(from), sample(to));
            let held = |screen: &BottomScreen| BottomScreen { held: Some(Held::Key(key)), ..screen.clone() };
            let canvas = stepped(&held(&shown), &held(&next), theme);
            assert!(canvas.pixels() == drawn_bottom(&held(&next), theme).pixels(), "{to}: parts differ");
            let warning = theme.palette().warning;
            assert!(count(&canvas, area, warning) > count(&drawn_bottom(&next, theme), area, warning), "{to}: dark");
        }
    }
}
