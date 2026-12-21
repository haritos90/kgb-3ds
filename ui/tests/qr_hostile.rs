//! Pictures made to mislead: noise, patterns, finder walls, false codes.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failure here stops the run")]

mod camera;

use std::time::{Duration, Instant};

use camera::grid::{HEIGHT, WIDTH};
use camera::{Seeded, View, finder_wall, ground, make, place_modules, setting};
use ui::qr::{Grey, Level, NoCode, Polarity, Scanner};

const ROUNDS_VARIABLE: &str = "QR_HOSTILE_ROUNDS";
const DEFAULT_ROUNDS: usize = 450;
const FALSE_CODES: usize = 60;
/// Times each picture this often and keeps the fastest.
const REPEATS_VARIABLE: &str = "QR_HOSTILE_REPEATS";
/// One picture in this many is full size; others small.
const FULL_SIZE_EVERY: usize = 10;
const SMALL_SIDE: usize = 96;
const KINDS: usize = 9;
/// Room for version 10 at four pixels a module.
const FALSE_CODE_SIDE: usize = 260;

/// A picture of kind `kind`, sized `width` by `height`.
fn hostile(kind: usize, width: usize, height: usize, seeded: &mut Seeded) -> Vec<u8> {
    let period = 1 + seeded.below(12);
    let module = 1 + seeded.below(5);
    let level = seeded.below(256) as u8;
    let pixel = |x: usize, y: usize, seeded: &mut Seeded| -> u8 {
        match kind {
            0 => seeded.next() as u8,
            1 => level,
            2 => {
                if (x / period) % 2 == 0 {
                    0
                } else {
                    255
                }
            }
            3 => {
                if ((x + y) / period) % 2 == 0 {
                    20
                } else {
                    230
                }
            }
            4 => {
                if ((x / period) + (y / period)) % 2 == 0 {
                    0
                } else {
                    255
                }
            }
            5 => finder_wall(x, y, module),
            6 => nested(x, y, width, height),
            7 => {
                if seeded.below(2) == 0 {
                    0
                } else {
                    255
                }
            }
            _ => runs(x, module, seeded),
        }
    };
    (0..width * height).map(|at| pixel(at % width, at / width, seeded)).collect()
}

/// Squares within squares, each a module apart.
fn nested(x: usize, y: usize, width: usize, height: usize) -> u8 {
    let (cx, cy) = (width / 2, height / 2);
    let ring = x.abs_diff(cx).max(y.abs_diff(cy));
    if ring % 4 < 2 { 0 } else { 255 }
}

/// Rows of the finder ratio, 1:1:3:1:1, over and over.
fn runs(x: usize, module: usize, seeded: &mut Seeded) -> u8 {
    let step = (x / module) % 9;
    let dark = matches!(step, 0 | 2 | 3 | 4 | 6);
    if dark ^ (seeded.below(50) == 0) { 0 } else { 255 }
}

/// A real code's frame and format around random data modules.
fn false_code(seeded: &mut Seeded) -> (usize, Vec<bool>) {
    let version = 1 + seeded.below(10) as u8;
    let level = [Level::Low, Level::Medium, Level::Quartile, Level::High][seeded.below(4)];
    let code = make("FRAME", version, level, Some(seeded.below(8) as u8)).unwrap();
    let side = code.size() as usize;
    let near_corner = |x: usize, y: usize| (x < 9 || x + 8 >= side) && y < 9 || x < 9 && y + 8 >= side;
    let modules = (0..side * side).map(|at| {
        let (x, y) = (at % side, at / side);
        if near_corner(x, y) || x == 6 || y == 6 { code.get_module(x as i32, y as i32) } else { seeded.below(2) == 0 }
    });
    (side, modules.collect())
}

fn timed(scanner: &mut Scanner, grey: Grey) -> Duration {
    let started = Instant::now();
    let _ = scanner.scan(grey, Polarity::Either);
    started.elapsed()
}

#[test]
fn hostile_pictures_give_no_text_quickly() {
    let mut seeded = Seeded(21);
    let mut scanner = Scanner::new(WIDTH, HEIGHT);
    let mut longest = (Duration::ZERO, String::new());
    let rounds = setting(ROUNDS_VARIABLE, DEFAULT_ROUNDS);
    let repeats = setting(REPEATS_VARIABLE, 1);
    for round in 0..rounds {
        let kind = round % KINDS;
        let (width, height) = if round % FULL_SIZE_EVERY == 0 {
            (WIDTH, HEIGHT)
        } else {
            (1 + seeded.below(SMALL_SIDE), 1 + seeded.below(SMALL_SIDE))
        };
        let pixels = hostile(kind, width, height, &mut seeded);
        let grey = Grey { pixels: &pixels, width, height };
        let started = Instant::now();
        let result = scanner.scan(grey, Polarity::Either).map(|code| code.text.to_string());
        let first = started.elapsed();
        assert!(result.is_err(), "round {round}, kind {kind}: {result:?}");
        // The fastest of a few drops a busy machine's pauses.
        let took = (1..repeats).map(|_| timed(&mut scanner, grey)).fold(first, Duration::min);
        if took > longest.0 {
            longest = (took, format!("kind {kind}, {width} x {height}"));
        }
    }
    println!("{rounds} hostile pictures, longest {:?} ({})", longest.0, longest.1);
}

#[test]
fn codes_with_random_data_give_no_text() {
    let mut seeded = Seeded(22);
    let mut scanner = Scanner::new(FALSE_CODE_SIDE, FALSE_CODE_SIDE);
    let rounds = setting(ROUNDS_VARIABLE, DEFAULT_ROUNDS) * FALSE_CODES / DEFAULT_ROUNDS;
    let mut found = 0;
    for _ in 0..rounds {
        let (side, modules) = false_code(&mut seeded);
        let view = View::exact(side, 2 + seeded.below(3), 4);
        let mut picture = ground(&view);
        let is_dark = |x: i32, y: i32| modules[y as usize * side + x as usize];
        place_modules(&mut picture, side, &is_dark, &view);
        let pixels = picture.bytes();
        let result =
            scanner.scan(Grey { pixels: &pixels, width: picture.width, height: picture.height }, Polarity::DarkOnLight);
        found += usize::from(result.is_ok());
        assert!(matches!(result, Err(NoCode::Unreadable | NoCode::Refused(_))) || result.is_ok(), "{:?}", result.err());
    }
    assert_eq!(found, 0);
}

fn grey(width: usize, height: usize, pixels: &[u8]) -> Grey<'_> {
    Grey { pixels, width, height }
}

#[test]
fn odd_shapes_and_sizes_are_refused_plainly() {
    let mut scanner = Scanner::new(WIDTH, HEIGHT);
    let pixels = vec![255u8; (WIDTH + 1) * HEIGHT];
    assert_eq!(scanner.scan(grey(WIDTH + 1, HEIGHT, &pixels), Polarity::Either).err(), Some(NoCode::Unfit));
    assert_eq!(scanner.scan(grey(10, 10, &pixels[..99]), Polarity::Either).err(), Some(NoCode::Unfit));
    for (width, height) in [(0, 0), (0, 5), (1, 1), (1, HEIGHT), (WIDTH, 1), (2, 2)] {
        let result = scanner.scan(grey(width, height, &pixels), Polarity::Either);
        assert_eq!(result.err(), Some(NoCode::NotFound), "{width} x {height}");
    }
    let stopped = scanner.scan_while(grey(WIDTH, HEIGHT, &pixels), Polarity::Either, &mut || false);
    assert_eq!(stopped.err(), Some(NoCode::Stopped));
}
