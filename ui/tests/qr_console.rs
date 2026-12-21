//! What reads at the console camera's 400x240, and how fast.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failure here stops the run")]

mod camera;

use std::time::{Duration, Instant};

use camera::effects::{blur, clutter, noise};
use camera::grid::{HEIGHT, WIDTH};
use camera::{Picture, View, draw, finder_wall, ground, link, make, place, setting, smallest};
use qrcodegen::QrCode;
use ui::qr::{Grey, Level, Polarity, Scanner};

/// The code's height, without quiet zone, over the picture's.
const SHARE: f64 = 0.6;
/// Nearly the whole height, for the longest links.
const FULL_SHARE: f64 = 0.95;
const TILT: f64 = 20.0;
const LARGEST_TRIED: u8 = 20;
const TIMING_VARIABLE: &str = "QR_TIMING_ROUNDS";
const DEFAULT_TIMING_ROUNDS: usize = 3;
/// Names the one case to time, for counting its instructions.
const ONLY_VARIABLE: &str = "QR_TIMING_ONLY";

/// The camera's softness and grain, as the console's sensor gives.
fn as_camera(picture: &mut Picture) {
    blur(picture, 0.6);
    noise(picture, 4.0, 7);
}

/// A picture of `code` filling `share`, flat or tilted.
fn framed_at(code: &QrCode, tilt: f64, share: f64) -> Picture {
    let view = View { yaw: tilt, samples: 2, ..View::new(WIDTH, HEIGHT, code.size() as usize, share) };
    let mut picture = draw(code, &view);
    as_camera(&mut picture);
    picture
}

fn framed(code: &QrCode, tilt: f64) -> Picture {
    framed_at(code, tilt, SHARE)
}

fn reads(scanner: &mut Scanner, picture: &Picture, text: &str) -> bool {
    let pixels = picture.bytes();
    let grey = Grey { pixels: &pixels, width: picture.width, height: picture.height };
    scanner.scan(grey, Polarity::DarkOnLight).is_ok_and(|code| code.text == text)
}

/// The largest version read, and the last read without gaps.
fn largest(scanner: &mut Scanner, tilt: f64) -> (u8, u8) {
    let results: Vec<bool> = (1..=LARGEST_TRIED)
        .map(|version| {
            let text = link(10 + 4 * usize::from(version), u64::from(version));
            let code = make(&text, version, Level::Medium, None).unwrap();
            reads(scanner, &framed(&code, tilt), &text)
        })
        .collect();
    let any = results.iter().rposition(|read| *read).map_or(0, |at| at + 1) as u8;
    let all = results.iter().position(|read| !read).unwrap_or(results.len()) as u8;
    (any, all)
}

#[test]
fn the_largest_flat_version() {
    let (any, all) = largest(&mut Scanner::new(WIDTH, HEIGHT), 0.0);
    println!("flat, {:.0} % of the height, level M: all to {all} read, largest {any}", SHARE * 100.0);
    assert!(all >= 14, "{all}");
}

#[test]
fn the_largest_tilted_version() {
    let (any, all) = largest(&mut Scanner::new(WIDTH, HEIGHT), TILT);
    println!("tilted {TILT} degrees, level M: all to {all} read, largest {any}");
    assert!(all >= 14, "{all}");
}

#[test]
fn links_of_each_length() {
    let mut scanner = Scanner::new(WIDTH, HEIGHT);
    println!("link | level | version | modules | pixels a module | flat | tilted | flat at 95 %");
    let mut short_reads = true;
    for length in [100, 300, 1023] {
        for level in [Level::Low, Level::Medium] {
            let text = link(length, length as u64);
            let code = smallest(&text, level).unwrap();
            let side = code.size();
            let pixels = SHARE * HEIGHT as f64 / f64::from(side);
            let flat = reads(&mut scanner, &framed(&code, 0.0), &text);
            let tilted = reads(&mut scanner, &framed(&code, TILT), &text);
            let full = reads(&mut scanner, &framed_at(&code, 0.0, FULL_SHARE), &text);
            let version = code.version().value();
            println!("{length} | {level:?} | {version} | {side} | {pixels:.2} | {flat} | {tilted} | {full}");
            if length <= 300 {
                short_reads &= flat && tilted;
            }
        }
    }
    assert!(short_reads);
}

/// Mean time per scan of `picture` over `rounds`.
fn timed(scanner: &mut Scanner, picture: &Picture, rounds: usize, polarity: Polarity) -> (Duration, bool) {
    let pixels = picture.bytes();
    let grey = Grey { pixels: &pixels, width: picture.width, height: picture.height };
    let read = scanner.scan(grey, polarity).is_ok();
    let started = Instant::now();
    (0..rounds).for_each(|_| {
        let _ = scanner.scan(grey, polarity);
    });
    (started.elapsed() / rounds.max(1) as u32, read)
}

#[test]
fn time_per_picture() {
    let rounds = setting(TIMING_VARIABLE, DEFAULT_TIMING_ROUNDS);
    let mut scanner = Scanner::new(WIDTH, HEIGHT);
    let easy_text = link(40, 1);
    let easy = framed(&smallest(&easy_text, Level::Medium).unwrap(), 0.0);
    let hard_text = link(300, 2);
    let hard_code = smallest(&hard_text, Level::Medium).unwrap();
    let view = View { yaw: 25.0, turn: 30.0, samples: 2, ..View::new(WIDTH, HEIGHT, hard_code.size() as usize, 0.62) };
    let mut hard = ground(&view);
    clutter(&mut hard, 4, 80);
    place(&mut hard, &hard_code, &view);
    as_camera(&mut hard);
    let mut empty = ground(&view);
    clutter(&mut empty, 5, 200);
    as_camera(&mut empty);
    let mut wall = Picture { pixels: vec![0.0; WIDTH * HEIGHT], width: WIDTH, height: HEIGHT };
    wall.pixels
        .iter_mut()
        .enumerate()
        .for_each(|(at, pixel)| *pixel = f64::from(finder_wall(at % WIDTH, at / WIDTH, 4)));
    let cases = [
        ("easy code", &easy, Polarity::DarkOnLight),
        ("hard code", &hard, Polarity::DarkOnLight),
        ("no code", &empty, Polarity::DarkOnLight),
        ("no code, both polarities", &empty, Polarity::Either),
        ("finder wall, both polarities", &wall, Polarity::Either),
    ];
    println!("work memory: {} bytes for {WIDTH} x {HEIGHT}", scanner.work_bytes());
    println!("work memory: {} bytes for 640 x 480", Scanner::new(640, 480).work_bytes());
    let only = std::env::var(ONLY_VARIABLE).ok();
    let chosen = |name: &str| only.as_deref().is_none_or(|only| only == name);
    for (name, picture, polarity) in cases.into_iter().filter(|case| chosen(case.0)) {
        let (time, read) = timed(&mut scanner, picture, rounds, polarity);
        println!("{name}: {time:?} a picture, read {read}");
    }
}
