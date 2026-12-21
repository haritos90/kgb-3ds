//! Camera framing: turned, tilted, near, far, bent, mirrored, doubled.
#![expect(clippy::expect_used, reason = "a failure here stops the run")]

mod camera;

use camera::effects::clutter;
use camera::grid::{Case, HEIGHT, WIDTH, case, codes, holds_floor, must_read, view};
use camera::{View, draw, ground, link, place, smallest};
use ui::qr::{Grey, Level, Polarity, Scanner};

/// Every case in `values` for both codes.
fn sweep(label: &str, values: &[f64], share: f64, change: impl Fn(&mut View, f64)) -> Vec<Case> {
    let mut cases = Vec::new();
    for (code, text) in &codes() {
        for value in values {
            let mut view = view(code, share);
            change(&mut view, *value);
            cases.push(case(format!("{label} {value} v{}", code.version().value()), code, text, view, |_| {}));
        }
    }
    cases
}

#[test]
fn turned_in_steps() {
    let steps: Vec<f64> = (0..24).map(|step| f64::from(step) * 15.0 + 7.0).collect();
    must_read(&sweep("turn", &steps, 0.7, |view, turn| view.turn = turn));
}

#[test]
fn small_and_turned_in_finer_steps() {
    let fine: Vec<f64> = (0..36).map(|step| f64::from(step) * 10.0 + 3.0).collect();
    holds_floor("turn, small", &sweep("turn", &fine, 0.45, |view, turn| view.turn = turn), 0.95);
}

#[test]
fn tilted_from_each_side() {
    let angles = [-35.0, -25.0, -15.0, 15.0, 25.0, 35.0];
    let mut cases = sweep("yaw", &angles, 0.65, |view, yaw| view.yaw = yaw);
    cases.extend(sweep("pitch", &angles, 0.65, |view, pitch| view.pitch = pitch));
    cases.extend(sweep("both", &[-20.0, 20.0], 0.65, |view, angle| {
        (view.yaw, view.pitch, view.turn) = (angle, angle, 30.0);
    }));
    must_read(&cases);
    let steep = [-55.0, -50.0, -45.0, -40.0, 40.0, 45.0, 50.0, 55.0];
    let mut hard = sweep("yaw", &steep, 0.6, |view, yaw| view.yaw = yaw);
    hard.extend(sweep("pitch", &steep, 0.6, |view, pitch| view.pitch = pitch));
    holds_floor("steep tilt", &hard, 0.9);
}

#[test]
fn near_and_far() {
    let mut cases = sweep("share", &[0.5, 0.65, 0.8, 0.95], 1.0, |view, share| view.module *= share);
    cases.extend(sweep("pixels a module", &[2.5, 3.0, 4.0, 5.0], 1.0, |view, pixels| view.module = pixels));
    must_read(&cases);
    let small = [1.4, 1.6, 1.8, 2.0, 2.2];
    holds_floor("small", &sweep("pixels a module", &small, 1.0, |view, pixels| view.module = pixels), 0.7);
}

#[test]
fn bent_by_the_lens() {
    let bends = [-0.12, -0.08, -0.04, 0.04, 0.08, 0.12];
    must_read(&sweep("barrel", &bends, 0.75, |view, barrel| view.barrel = barrel));
    holds_floor(
        "strong barrel",
        &sweep("barrel", &[-0.3, -0.22, -0.16, 0.16, 0.22, 0.3], 0.8, |view, barrel| view.barrel = barrel),
        0.8,
    );
}

#[test]
fn a_mirror_image_reads_as_mirrored() {
    let mut scanner = Scanner::new(WIDTH, HEIGHT);
    for (code, text) in &codes() {
        let view = View { mirrored: true, turn: 20.0, ..view(code, 0.7) };
        let picture = draw(code, &view);
        let pixels = picture.bytes();
        let read = scanner.scan(Grey { pixels: &pixels, width: WIDTH, height: HEIGHT }, Polarity::DarkOnLight).unwrap();
        assert!(read.mirrored);
        assert_eq!(read.text, text);
    }
}

#[test]
fn of_two_codes_the_nearer_the_middle_reads() {
    let (left_text, right_text) = (link(30, 1), link(30, 2));
    let left = smallest(&left_text, Level::Medium).unwrap();
    let right = smallest(&right_text, Level::Medium).unwrap();
    let mut scanner = Scanner::new(WIDTH, HEIGHT);
    for (left_at, right_at, expected) in [(0.25, 0.7, &right_text), (0.32, 0.77, &left_text)] {
        let left_view = View { centre: (left_at, 0.5), ..view(&left, 0.5) };
        let right_view = View { centre: (right_at, 0.5), ..view(&right, 0.5) };
        let mut picture = ground(&left_view);
        place(&mut picture, &left, &left_view);
        place(&mut picture, &right, &right_view);
        let pixels = picture.bytes();
        let read = scanner.scan(Grey { pixels: &pixels, width: WIDTH, height: HEIGHT }, Polarity::DarkOnLight).unwrap();
        assert_eq!(read.text, expected);
    }
}

#[test]
fn a_thin_quiet_zone_on_a_busy_ground() {
    let mut cases = Vec::new();
    for (code, text) in &codes() {
        for quiet in [1.0, 2.0, 3.0] {
            let view = View { quiet, ..view(code, 0.7) };
            let mut picture = ground(&view);
            clutter(&mut picture, quiet as u64, 60);
            place(&mut picture, code, &view);
            let name = format!("quiet {quiet} v{}", code.version().value());
            cases.push(Case { name, picture, text: text.clone(), polarity: Polarity::DarkOnLight });
        }
    }
    must_read(&cases);
}
