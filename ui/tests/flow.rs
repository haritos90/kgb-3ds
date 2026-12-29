//! The first tab's arrows move while jobs run.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::model::{BottomScreen, Flowing, Held, Tab};
use ui::palette::{Theme, ThemePalette};
use ui::screens::{BOTTOM, draw_bottom, redraw_bottom};

/// The first tab's arrows' box, clear of mark and label.
const FLOW_BOX: Area = (14, 207, 16, 16);
/// The Music note's box, clear of mark and label.
const NOTE_BOX: Area = (144, 207, 16, 16);
/// Steps the arrows take through their box.
const ARROW_STEPS: u32 = 8;
/// Poses in the Music note's dance.
const NOTE_POSES: u32 = 8;
/// Resting samples beside those half way, open and closed.
const FLOWS: [(&str, &str); 3] =
    [("home-installing", "home-flow-half"), ("titles-panel", "titles-flow-half"), ("store-panel", "store-flow-half")];

/// Least distance across CIELAB's colour plane, lightness left out.
const COLOUR_APART: f64 = 30.0;
/// Least hue angle, in degrees, between two clearly coloured inks.
const HUE_APART: f64 = 40.0;
/// Chroma under which an ink reads grey, hue moot.
const GREY: f64 = 20.0;
/// Linear sRGB to CIE XYZ, then daylight white.
const TO_XYZ: [[f64; 3]; 3] = [[0.4124, 0.3576, 0.1805], [0.2126, 0.7152, 0.0722], [0.0193, 0.1192, 0.9505]];
const WHITE: [f64; 3] = [0.950_47, 1.0, 1.088_83];

/// `name` drawn in `theme`.
fn drawn(name: &str, theme: Theme) -> Canvas {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_palette(theme.palette());
    draw_bottom(&mut canvas, &sample(name));
    canvas
}

#[test]
fn the_arrows_flow_only_inside_their_box() {
    for theme in Theme::ALL {
        for (resting, name) in FLOWS {
            let (still, moved) = (drawn(resting, theme), drawn(name, theme));
            assert!(pixels(&moved, FLOW_BOX) != pixels(&still, FLOW_BOX), "{theme:?} {name}");
            // The tab's mark, name and all else stay untouched.
            for outside in [(0, 0, 320, 207), (0, 223, 320, 17), (0, 207, 14, 16), (30, 207, 290, 16)] {
                assert_same(&moved, &still, outside);
            }
        }
    }
}

#[test]
fn a_step_repaints_the_box_alone() {
    let mut canvas = bottom(&sample("home-flow-rest"));
    let next = sample("home-flow-half");
    assert!(redraw_bottom(&mut canvas, &sample("home-flow-rest"), &next));
    assert_same(&canvas, &bottom(&next), (0, 0, 320, 240));
    let stopped = sample("home-installing");
    assert!(redraw_bottom(&mut canvas, &next, &stopped));
    assert_same(&canvas, &bottom(&stopped), (0, 0, 320, 240));
    // From another tab they move too.
    let mut titles = bottom(&sample("titles-panel"));
    assert!(redraw_bottom(&mut titles, &sample("titles-panel"), &sample("titles-flow-half")));
    assert_same(&titles, &bottom(&sample("titles-flow-half")), (0, 0, 320, 240));
}

#[test]
fn every_flow_step_repaints_like_a_full_draw() {
    let steps = 2 * ARROW_STEPS;
    for theme in Theme::ALL {
        for base in [sample("home"), sample("home-installing"), sample("titles-panel")] {
            let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
            canvas.set_palette(theme.palette());
            draw_bottom(&mut canvas, &base);
            let mut shown = base.clone();
            for step in 0..steps {
                let next = BottomScreen { flow: Some(Flowing::jobs(step)), ..base.clone() };
                assert!(redraw_bottom(&mut canvas, &shown, &next), "{theme:?} step {step}");
                let mut full = Canvas::new(BOTTOM.0, BOTTOM.1);
                full.set_palette(theme.palette());
                draw_bottom(&mut full, &next);
                assert_same(&canvas, &full, (0, 0, 320, 240));
                shown = next;
            }
            assert!(redraw_bottom(&mut canvas, &shown, &base), "{theme:?} stop");
            let mut full = Canvas::new(BOTTOM.0, BOTTOM.1);
            full.set_palette(theme.palette());
            draw_bottom(&mut full, &base);
            assert_same(&canvas, &full, (0, 0, 320, 240));
        }
    }
}

#[test]
fn a_page_without_tabs_keeps_its_pixels_as_jobs_run() {
    let reader = sample("reader-text-mid");
    let (running, later) = (
        BottomScreen { flow: Some(Flowing::jobs(2)), ..reader.clone() },
        BottomScreen { flow: Some(Flowing::jobs(5)), ..reader },
    );
    let mut canvas = bottom(&running);
    assert!(redraw_bottom(&mut canvas, &running, &later));
    assert_same(&canvas, &bottom(&later), (0, 0, 320, 240));
}

/// Pixels in the arrows' box drawn exactly `color`, in `theme`.
fn inked(name: &str, theme: Theme, color: u32) -> usize {
    pixels(&drawn(name, theme), FLOW_BOX).into_iter().filter(|pixel| *pixel == packed(color)).count()
}

#[test]
fn the_arrows_take_the_activity_colour_unless_held() {
    for theme in Theme::ALL {
        let colors = theme.palette();
        for name in ["home", "home-off", "titles-panel"] {
            assert_eq!(inked(name, theme, colors.success), 0, "{theme:?} {name}: idle arrows keep tab ink");
        }
        assert!(inked("home", theme, colors.open_tab_text) > 0, "{theme:?}: open idle Home uses tab ink");
        assert!(inked("titles-panel", theme, colors.muted_text) > 0, "{theme:?}: closed idle Home uses muted ink");
        for name in ["home-installing", "home-flow-half", "titles-flow-half", "store-flow-half"] {
            assert!(inked(name, theme, colors.success) > 0, "{theme:?} {name}");
        }
        let held = |color| inked("titles-flow-held-l", theme, color);
        assert!(held(colors.on_warning) > 0 && held(colors.success) == 0, "{theme:?}: held arrows take the held ink");
    }
}

#[test]
fn arrows_travel_through_their_box_and_come_back() {
    let base = sample("titles-panel");
    let shown = |flow| pixels(&bottom(&BottomScreen { flow, ..base.clone() }), FLOW_BOX);
    let drawn = |step| shown(Some(Flowing::jobs(step)));
    // Step zero keeps the resting shape, painted in green.
    let held =
        |flow| pixels(&bottom(&BottomScreen { flow, held: Some(Held::Tab(Tab::Home)), ..base.clone() }), FLOW_BOX);
    assert!(held(Some(Flowing::jobs(0))) == held(None), "they start from where they rest");
    for theme in Theme::ALL {
        let colors = theme.palette();
        let rest = drawn_screen(&BottomScreen { flow: None, ..base.clone() }, theme);
        let start = drawn_screen(&BottomScreen { flow: Some(Flowing::jobs(0)), ..base.clone() }, theme);
        let greens = |canvas: &Canvas| {
            pixels(canvas, FLOW_BOX).into_iter().filter(|pixel| *pixel == packed(colors.success)).count()
        };
        assert_eq!(greens(&rest), 0, "{theme:?}: resting arrows have no green");
        assert!(greens(&start) > 0, "{theme:?}: step zero starts in green");
    }
    for step in 0..ARROW_STEPS {
        assert!(drawn(step) == drawn(step + ARROW_STEPS), "step {step}");
        assert!((0..step).all(|earlier| drawn(earlier) != drawn(step)), "step {step} stands still");
    }
}

/// `color` in CIELAB: lightness, then its a and b axes.
fn lab(color: u32) -> [f64; 3] {
    let linear = [16, 8, 0].map(|shift| {
        let share = f64::from((color >> shift) & 0xFF) / 255.0;
        if share <= 0.040_45 { share / 12.92 } else { ((share + 0.055) / 1.055).powf(2.4) }
    });
    let bent: [f64; 3] = std::array::from_fn(|i| {
        let amount = TO_XYZ[i].iter().zip(linear).map(|(weight, part)| weight * part).sum::<f64>() / WHITE[i];
        if amount > 0.008_856 { amount.cbrt() } else { 7.787 * amount + 16.0 / 116.0 }
    });
    [116.0 * bent[1] - 16.0, 500.0 * (bent[0] - bent[1]), 200.0 * (bent[1] - bent[2])]
}

/// Whether two inks differ in colour, not only in lightness.
fn is_apart(one: u32, other: u32) -> bool {
    let ([_, one_a, one_b], [_, other_a, other_b]) = (lab(one), lab(other));
    let turn = (one_b.atan2(one_a) - other_b.atan2(other_a)).to_degrees().rem_euclid(360.0);
    let is_grey = one_a.hypot(one_b).min(other_a.hypot(other_b)) < GREY;
    (one_a - other_a).hypot(one_b - other_b) >= COLOUR_APART && (is_grey || turn.min(360.0 - turn) >= HUE_APART)
}

#[test]
fn moving_signs_differ_in_colour_from_the_inks_beside_them() {
    for theme in Theme::ALL {
        let colors = theme.palette();
        let inks = [("resting", colors.muted_text), ("open tab", colors.open_tab_text), ("primary", colors.primary)];
        for (name, ink) in inks {
            assert!(is_apart(colors.music_flow, ink), "{theme:?}: the note is near the {name} ink");
        }
    }
}

/// `screen` drawn in `theme`.
fn drawn_screen(screen: &BottomScreen, theme: Theme) -> Canvas {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_palette(theme.palette());
    draw_bottom(&mut canvas, screen);
    canvas
}

#[test]
fn the_music_note_dances_only_inside_its_box() {
    let bases = [sample("music-list-idle"), sample("titles-panel"), sample("home-off")];
    for theme in Theme::ALL {
        for base in &bases {
            let still = drawn_screen(base, theme);
            for step in 0..NOTE_POSES {
                let moved = drawn_screen(&BottomScreen { flow: Some(Flowing::song(step)), ..base.clone() }, theme);
                assert!(pixels(&moved, NOTE_BOX) != pixels(&still, NOTE_BOX), "{theme:?} step {step}");
                for outside in [(0, 0, 320, 207), (0, 223, 320, 17), (0, 207, 144, 16), (160, 207, 160, 16)] {
                    assert_same(&moved, &still, outside);
                }
            }
        }
    }
}

#[test]
fn every_note_step_repaints_like_a_full_draw() {
    for theme in Theme::ALL {
        for base in [sample("music-list-idle"), sample("titles-panel")] {
            let mut canvas = drawn_screen(&base, theme);
            let mut shown = base.clone();
            for step in 0..NOTE_POSES {
                let next = BottomScreen { flow: Some(Flowing::song(step)), ..base.clone() };
                assert!(redraw_bottom(&mut canvas, &shown, &next), "{theme:?} step {step}");
                assert_same(&canvas, &drawn_screen(&next, theme), (0, 0, 320, 240));
                shown = next;
            }
            assert!(redraw_bottom(&mut canvas, &shown, &base), "{theme:?} stop");
            assert_same(&canvas, &drawn_screen(&base, theme), (0, 0, 320, 240));
        }
    }
}

#[test]
fn dancing_note_takes_the_themes_colour_unless_held() {
    let count = |canvas: &Canvas, color: u32| {
        pixels(canvas, NOTE_BOX).into_iter().filter(|pixel| *pixel == packed(color)).count()
    };
    for theme in Theme::ALL {
        let colors = theme.palette();
        for base in [sample("music-list-idle"), sample("titles-panel"), sample("home")] {
            let resting = drawn_screen(&base, theme);
            assert_eq!(count(&resting, colors.music_flow), 0, "{theme:?}: resting note keeps its ink");
            let dancing = drawn_screen(&BottomScreen { flow: Some(Flowing::song(5)), ..base.clone() }, theme);
            assert!(count(&dancing, colors.music_flow) > 0, "{theme:?}: dancing note takes flow ink");
            let held = drawn_screen(
                &BottomScreen { flow: Some(Flowing::song(5)), held: Some(Held::Tab(Tab::Music)), ..base },
                theme,
            );
            assert!(
                count(&held, colors.on_warning) > 0 && count(&held, colors.music_flow) == 0,
                "{theme:?}: held note takes the held ink"
            );
        }
    }
}
