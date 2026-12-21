//! Poor light and a poor lens: blur, noise, shade, glare.
#![expect(clippy::expect_used, reason = "a failure here stops the run")]

mod camera;

use camera::effects::{blur, contrast, cover, glare, invert, noise, shadow, slope};
use camera::grid::{Case, HEIGHT, WIDTH, case, codes, holds_floor, must_read, view};
use camera::{Picture, View, draw, link, smallest};
use ui::qr::{Grey, Level, Polarity, Scanner};

/// Every value of `values` applied to both codes.
fn sweep(label: &str, values: &[f64], effect: impl Fn(&mut Picture, f64)) -> Vec<Case> {
    let mut cases = Vec::new();
    for (code, text) in &codes() {
        for value in values {
            let name = format!("{label} {value} v{}", code.version().value());
            cases.push(case(name, code, text, view(code, 0.7), |picture| effect(picture, *value)));
        }
    }
    cases
}

#[test]
fn blurred() {
    must_read(&sweep("blur", &[0.5, 1.0, 1.4], blur));
    holds_floor("heavy blur", &sweep("blur", &[1.8, 2.2, 2.6, 3.0], blur), 0.25);
}

#[test]
fn noisy() {
    must_read(&sweep("noise", &[4.0, 8.0, 16.0], |picture, sigma| noise(picture, sigma, sigma as u64)));
    let heavy = sweep("noise", &[24.0, 32.0, 40.0, 48.0], |picture, sigma| noise(picture, sigma, sigma as u64));
    holds_floor("heavy noise", &heavy, 0.85);
}

#[test]
fn light_falling_off_across() {
    let angles = [0.0, 45.0, 90.0, 160.0, 250.0, 315.0];
    must_read(&sweep("slope to 0.3", &angles, |picture, angle| slope(picture, angle, 0.3, 1.0)));
    let steep = sweep("slope to 0.12", &angles, |picture, angle| slope(picture, angle, 0.12, 1.0));
    holds_floor("slope to 0.12", &steep, 0.9);
}

#[test]
fn a_shadow_across_the_code() {
    let angles = [0.0, 30.0, 75.0, 120.0, 200.0, 290.0];
    must_read(&sweep("shadow half", &angles, |picture, angle| shadow(picture, (0.5, 0.45), angle, 0.5, 3.0)));
    let deep = sweep("shadow deep", &angles, |picture, angle| shadow(picture, (0.52, 0.5), angle, 0.75, 1.0));
    holds_floor("deep shadow", &deep, 0.58);
}

#[test]
fn a_glare_spot() {
    let spots = [(0.5, 0.5), (0.4, 0.35), (0.62, 0.6), (0.45, 0.7)];
    let at = |index: f64| spots[index as usize];
    must_read(&sweep("glare", &[0.0, 1.0, 2.0, 3.0], |picture, index| glare(picture, at(index), 25.0, 120.0)));
    let bright = sweep("bright glare", &[0.0, 1.0, 2.0, 3.0], |picture, index| glare(picture, at(index), 40.0, 210.0));
    holds_floor("bright glare", &bright, 0.85);
}

#[test]
fn low_contrast() {
    let ranges = [(70.0, 170.0), (100.0, 150.0), (110.0, 145.0)];
    let at = |index: f64| ranges[index as usize];
    must_read(&sweep("contrast", &[0.0, 1.0, 2.0], |picture, index| contrast(picture, at(index).0, at(index).1)));
    let faint = [(115.0, 138.0), (120.0, 136.0), (122.0, 134.0)];
    let at = |index: f64| faint[index as usize];
    let cases = sweep("faint", &[0.0, 1.0, 2.0], |picture, index| {
        contrast(picture, at(index).0, at(index).1);
        noise(picture, 2.0, 5);
    });
    holds_floor("faint", &cases, 0.8);
}

#[test]
fn light_on_dark_reads_when_asked() {
    let mut scanner = Scanner::new(WIDTH, HEIGHT);
    for (code, text) in &codes() {
        let mut picture = draw(code, &view(code, 0.7));
        invert(&mut picture);
        let pixels = picture.bytes();
        let grey = Grey { pixels: &pixels, width: WIDTH, height: HEIGHT };
        for polarity in [Polarity::LightOnDark, Polarity::Either] {
            let read = scanner.scan(grey, polarity).unwrap();
            assert!(read.light_on_dark);
            assert_eq!(read.text, text);
        }
        assert!(scanner.scan(grey, Polarity::DarkOnLight).is_err());
    }
}

#[test]
fn a_corner_partly_covered() {
    let text = link(60, 9);
    let code = smallest(&text, Level::High).unwrap();
    let side = f64::from(code.size());
    let module = 0.7 * HEIGHT as f64 / (side + 8.0);
    // Modules from the code's middle to the disc's centre.
    let at = |offset: f64| {
        let (x, y) = (WIDTH as f64 / 2.0 + offset * module, HEIGHT as f64 / 2.0 + offset * module);
        (x / WIDTH as f64, y / HEIGHT as f64)
    };
    let blot = |offset: f64, modules: f64, value: f64| {
        let name = format!("disc of {modules} modules at {offset}, grey {value}");
        case(name, &code, &text, view(&code, 0.7), |picture| cover(picture, at(offset), modules * module, value))
    };
    let far_corner = |modules: f64| side / 2.0 - modules / 2.0;
    must_read(&[
        blot(far_corner(4.0), 4.0, 200.0),
        blot(far_corner(5.0), 5.0, 40.0),
        blot(far_corner(6.0), 6.0, 128.0),
    ]);
    let more = [7.0, 8.0, 9.0, 10.0].map(|modules| blot(far_corner(modules), modules, 40.0 + 16.0 * modules));
    holds_floor("disc over the far corner", &more, 0.75);
    let finder = [1.0, 1.5, 2.0, 2.5].map(|modules| blot(-side / 2.0, modules, 128.0));
    holds_floor("disc over a finder's outer corner", &finder, 0.5);
}

#[test]
fn a_phone_screen_at_an_angle() {
    let mut cases = Vec::new();
    for (code, text) in &codes() {
        for (yaw, turn) in [(25.0, 10.0), (-30.0, 200.0), (20.0, 100.0)] {
            let view = View { yaw, turn, pitch: 10.0, ..view(code, 0.7) };
            let name = format!("screen yaw {yaw} turn {turn} v{}", code.version().value());
            cases.push(case(name, code, text, view, |picture| {
                glare(picture, (0.45, 0.4), 35.0, 90.0);
                blur(picture, 0.8);
                noise(picture, 6.0, 3);
            }));
        }
    }
    holds_floor("phone screen", &cases, 0.8);
}
