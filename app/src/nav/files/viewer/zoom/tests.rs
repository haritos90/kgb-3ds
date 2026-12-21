//! Zoom and pan of a held picture.

use ui::model::{Bottom, BottomScreen, Key, PictureControls, Tab, Top, TopScreen, Touch, Zooming};
use ui::screens::PICTURE_WINDOW;

use super::super::tests::{gradient, settled, view};
use crate::nav::Flow;
use crate::nav::tests::shoulders::together;
use crate::nav::tests::{on, select};
use crate::tests::Bench;
use crate::whole::FsExt;

/// Pixels of the fitted picture, and of a window.
const FITTED: usize = 400 * 240;
const WINDOW: usize = PICTURE_WINDOW.0 * PICTURE_WINDOW.1;

/// A card holding the pictures `named`, on the Files tab.
fn card(name: &str, named: &[(&str, Vec<u8>)]) -> Bench {
    let mut bench = on(name, Tab::Home);
    named.iter().for_each(|(file, bytes)| bench.app.sd.write_all(&format!("/{file}"), bytes).unwrap());
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    bench
}

fn controls(screens: &(TopScreen, BottomScreen)) -> PictureControls {
    let Bottom::Picture(controls) = &screens.1.body else { panic!("not the picture page") };
    controls.clone()
}

fn zoom_of(screens: &(TopScreen, BottomScreen)) -> Zooming {
    controls(screens).zoom.expect("a held picture can zoom")
}

fn rows_of(screens: &(TopScreen, BottomScreen)) -> usize {
    let Top::Picture(rows) = &screens.0.body else { panic!("not the picture") };
    rows.len()
}

/// What the bottom line names, key labels in order.
fn named(screens: &(TopScreen, BottomScreen)) -> Vec<String> {
    screens.0.hints.iter().map(|hint| hint.label.to_string()).collect()
}

#[test]
fn a_held_picture_zooms_through_its_steps_and_back_to_fit() {
    let mut bench = card("zoom-steps", &[("photo.bmp", gradient(640, 480))]);
    let fitted = view(&mut bench, "photo.bmp");
    assert_eq!((zoom_of(&fitted).percent, rows_of(&fitted)), (None, FITTED));
    assert_eq!(named(&fitted), ["Zoom", "Back"], "the line names A while fitted");
    let mut seen = Vec::new();
    for _ in 0..4 {
        bench.press(Key::A);
        let shown = bench.screens();
        seen.push((zoom_of(&shown).percent, rows_of(&shown)));
    }
    assert_eq!(seen, [(Some(100), WINDOW), (Some(200), WINDOW), (Some(400), WINDOW), (None, FITTED)]);
    // Tapping the Zoom button is A.
    bench.tap(Touch::Key(Key::A));
    assert_eq!(zoom_of(&bench.screens()).percent, Some(100));
}

#[test]
fn a_picture_that_fits_at_its_own_size_skips_that_step() {
    let mut bench = card("zoom-small", &[("small.bmp", gradient(240, 160))]);
    view(&mut bench, "small.bmp");
    bench.press(Key::A);
    assert_eq!(zoom_of(&bench.screens()).percent, Some(200));
}

#[test]
fn the_pad_pans_a_zoomed_picture_and_stops_at_its_edges() {
    let mut bench = card("zoom-pad", &[("photo.bmp", gradient(640, 480))]);
    view(&mut bench, "photo.bmp");
    bench.press(Key::A);
    let first = zoom_of(&bench.screens()).seen;
    assert_eq!((first.left, first.top), (120, 129), "100% opens on the middle");
    bench.press(Key::Right);
    let moved = zoom_of(&bench.screens()).seen;
    assert_eq!((moved.left, moved.top), (first.left + 32, first.top));
    for _ in 0..20 {
        bench.press(Key::Right);
        bench.press(Key::Down);
    }
    let last = zoom_of(&bench.screens()).seen;
    assert_eq!((last.right, last.bottom), (640, 480), "held inside the picture");
    for _ in 0..40 {
        bench.press(Key::Left);
        bench.press(Key::Up);
    }
    let start = zoom_of(&bench.screens()).seen;
    assert_eq!((start.left, start.top), (0, 0));
}

#[test]
fn a_drag_pans_both_ways_and_other_keys_still_work() {
    let mut bench = card("zoom-drag", &[("photo.bmp", gradient(640, 480))]);
    view(&mut bench, "photo.bmp");
    bench.press(Key::A);
    let first = zoom_of(&bench.screens()).seen;
    bench.tap(Touch::Pan { x: 20, y: -15 });
    let dragged = zoom_of(&bench.screens()).seen;
    assert_eq!((dragged.left, dragged.top), (first.left + 20, first.top - 15));
    bench.tap(Touch::Pan { x: -1000, y: 1000 });
    let edge = zoom_of(&bench.screens()).seen;
    assert_eq!((edge.left, edge.bottom), (0, 480));
}

#[test]
fn left_and_right_step_the_folder_only_while_fitted() {
    let pictures = [("a.bmp", gradient(640, 480)), ("b.bmp", gradient(640, 480))];
    let mut bench = card("zoom-steps-folder", &pictures);
    let name = |shown: &(TopScreen, BottomScreen)| controls(shown).name;
    assert_eq!(name(&view(&mut bench, "a.bmp")), "a.bmp");
    bench.press(Key::A);
    let zoomed = bench.screens();
    assert_eq!(named(&zoomed), ["Zoom", "Pan", "Back"], "the line names the pad while zoomed");
    assert!(!controls(&zoomed).has_next && !controls(&zoomed).has_previous, "the step buttons rest");
    assert_eq!(controls(&zoomed).switch, None, "Fill rests");
    bench.press(Key::Right);
    assert_eq!(name(&bench.screens()), "a.bmp", "Right pans, it does not step");
    // Back at Fit, Right steps again.
    for _ in 0..3 {
        bench.press(Key::A);
    }
    assert_eq!(zoom_of(&bench.screens()).percent, None);
    bench.press(Key::Right);
    assert_eq!(name(&settled(&mut bench)), "b.bmp");
}

#[test]
fn a_picture_held_takes_a_known_amount_and_is_let_go_after() {
    // The most pixels a picture may have: 1024 by 1024.
    let mut bench = card("zoom-held", &[("big.bmp", gradient(1024, 1024))]);
    view(&mut bench, "big.bmp");
    let held = |bench: &Bench| bench.nav.files.viewed.as_ref().map(|viewed| viewed.shown.held_bytes());
    // Pixels at 2 bytes each: picture, fitted screen, window.
    let (picture, fitted, window) = (1024 * 1024 * 2, 400 * 240 * 2, 400 * 222 * 2);
    assert_eq!(held(&bench), Some(picture + fitted));
    bench.press(Key::A);
    bench.screens();
    assert_eq!(held(&bench), Some(picture + fitted + window));
    assert_eq!(picture + fitted + window, 2_466_752);
    bench.press(Key::B);
    bench.screens();
    assert_eq!(held(&bench), None, "the list holds no picture");
}

#[test]
fn a_new_decode_lets_the_held_picture_go_first() {
    let mut bench = card("zoom-release", &[("a.bmp", gradient(640, 480)), ("b.bmp", gradient(320, 200))]);
    view(&mut bench, "a.bmp");
    bench.press(Key::A);
    bench.screens();
    // Y rests while zoomed, so zoom back first.
    for _ in 0..3 {
        bench.press(Key::A);
    }
    bench.press(Key::Right);
    // This frame starts the decode; the next brings it.
    bench.screens();
    let shown = bench.nav.files.viewed.as_ref().map(|viewed| &viewed.shown).expect("the old picture stays on screen");
    assert!(shown.picture.is_none(), "its pixels went when the next decode began");
    assert!(!shown.is_zoomed());
    assert_eq!(zoom_of(&settled(&mut bench)).percent, None);
}

#[test]
fn a_camera_photo_opens_as_a_plain_picture() {
    // The viewer reads bytes, so a made-up file stands in.
    let mut bench = card("zoom-mpo", &[("HNI_0001.MPO", gradient(640, 480))]);
    let shown = view(&mut bench, "HNI_0001.MPO");
    assert_eq!(controls(&shown).name, "HNI_0001.MPO");
    assert_eq!(zoom_of(&shown).seen.right, 640);
}

#[test]
fn pages_without_a_held_picture_take_no_pan() {
    let mut bench = card("zoom-other", &[("a.bmp", gradient(64, 48))]);
    select(&mut bench, "a.bmp");
    let before = bench.screens();
    bench.tap(Touch::Pan { x: 30, y: 30 });
    assert_eq!(bench.screens().0.body, before.0.body, "the list does not move");
}

#[test]
fn l_and_r_together_leave_a_picture_alone_fitted_or_zoomed() {
    let mut bench = card("zoom-chord", &[("a.bmp", gradient(640, 480)), ("b.bmp", gradient(640, 480))]);
    view(&mut bench, "a.bmp");
    for presses in [0, 1, 2] {
        for _ in 0..presses {
            bench.press(Key::A);
        }
        let seen = |shown: &(TopScreen, BottomScreen)| (controls(shown).name, zoom_of(shown).percent, named(shown));
        let before = seen(&bench.screens());
        assert!(matches!(together(&mut bench), Flow::Stay), "{presses} zooms: no keyboard opens");
        let after = bench.screens();
        assert!(matches!(after.0.body, Top::Picture(_)), "{presses} zooms: the picture stays");
        assert_eq!(seen(&after), before, "{presses} zooms");
        assert!(!before.2.iter().any(|label| label == "Search"), "{presses} zooms: the line names no search");
    }
}
