//! Encoder codes read back from pictures at every size.
#![expect(clippy::expect_used, reason = "a failure here stops the run")]

mod camera;

use camera::{LEVELS, View, draw, make, setting};
use qrcodegen::{QrCode, QrSegment};
use ui::qr::{Grey, Level, Polarity, Scanner};

/// Set to 1 for every mask at every scale.
const FULL_VARIABLE: &str = "QR_FULL_GRID";
/// Quick grid pictures stay under this many pixels a side.
const QUICK_SIDE: usize = 420;
const MAX_SCALE: usize = 8;

/// The longest repeat of `pattern` that fits, up to `most`.
fn fitting(pattern: &str, most: usize, version: u8, level: Level) -> String {
    let text = |length: usize| pattern.chars().cycle().take(length).collect::<String>();
    let (mut low, mut high) = (1, most);
    while low < high {
        let middle = (low + high).div_ceil(2);
        if make(&text(middle), version, level, Some(0)).is_some() { low = middle } else { high = middle - 1 }
    }
    text(low)
}

/// A case's text: digits, capitals, link, or a full code.
fn text_for(version: u8, level: Level, case: usize) -> String {
    let grow = usize::from(version);
    match case % 4 {
        0 => fitting("31415926535897932384626433832795", 10 + grow, version, level),
        1 => fitting("HTTPS://EXAMPLE.COM/A-B.C/", 12 + grow / 2, version, level),
        2 => fitting(&format!("https://example.com/files/{version}/{level:?}.cia"), 40, version, level),
        _ => fitting("9", 7089, version, level),
    }
}

fn scan(scanner: &mut Scanner, code: &QrCode, scale: usize) -> Option<(String, u8, Level)> {
    let side = code.size() as usize;
    let view = View::exact(side, scale, 4);
    let picture = draw(code, &view);
    let pixels = picture.bytes();
    let grey = Grey { pixels: &pixels, width: picture.width, height: picture.height };
    let read = scanner.scan(grey, Polarity::DarkOnLight).ok()?;
    Some((read.text.to_string(), read.version, read.level))
}

/// Reads every level of `versions` from pictures.
#[expect(clippy::print_stdout, reason = "test helper reports QR sweep totals")]
fn round_trips(versions: std::ops::RangeInclusive<u8>) {
    let full = setting(FULL_VARIABLE, 0) == 1;
    let largest = if full { (177 + 8) * MAX_SCALE } else { QUICK_SIDE };
    let mut scanner = Scanner::new(largest, largest);
    let mut failures = Vec::new();
    let mut cases = 0;
    for version in versions {
        for (at, level) in LEVELS.into_iter().enumerate() {
            let case = usize::from(version) * 4 + at;
            let masks: Vec<u8> = if full { (0..8).collect() } else { vec![(case % 8) as u8] };
            for mask in masks {
                let text = text_for(version, level, case + usize::from(mask));
                let code = make(&text, version, level, Some(mask)).expect("fits");
                let side = code.size() as usize + 8;
                let scales: Vec<usize> = if full {
                    (1..=MAX_SCALE).collect()
                } else {
                    let fitting = (QUICK_SIDE / side).clamp(1, MAX_SCALE);
                    vec![1 + case % fitting]
                };
                for scale in scales {
                    cases += 1;
                    if scan(&mut scanner, &code, scale) != Some((text.clone(), version, level)) {
                        failures.push(format!("version {version} {level:?} mask {mask} scale {scale}"));
                    }
                }
            }
        }
    }
    println!("{cases} cases, {} failed", failures.len());
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn versions_1_to_16_read_from_pictures() {
    round_trips(1..=16);
}

#[test]
fn versions_17_to_27_read_from_pictures() {
    round_trips(17..=27);
}

#[test]
fn versions_28_to_34_read_from_pictures() {
    round_trips(28..=34);
}

#[test]
fn versions_35_to_40_read_from_pictures() {
    round_trips(35..=40);
}

#[test]
fn every_scale_reads_small_codes() {
    let mut scanner = Scanner::new(QUICK_SIDE, QUICK_SIDE);
    for version in [1, 2, 3, 5] {
        for scale in 1..=MAX_SCALE {
            let code = make("HTTPS://A.B/C", version, Level::Medium, None).unwrap();
            let read = scan(&mut scanner, &code, scale);
            assert_eq!(read.map(|found| found.0).as_deref(), Some("HTTPS://A.B/C"), "{version} at {scale}");
        }
    }
}

#[test]
fn mixed_segments_read_as_one_text() {
    let segments = [
        QrSegment::make_alphanumeric("HTTPS://EXAMPLE.COM/"),
        QrSegment::make_numeric("2026"),
        QrSegment::make_bytes(b"/file.cia?x=1"),
    ];
    let code = QrCode::encode_segments(&segments, qrcodegen::QrCodeEcc::Medium).unwrap();
    let mut scanner = Scanner::new(QUICK_SIDE, QUICK_SIDE);
    let read = scan(&mut scanner, &code, 3).unwrap();
    assert_eq!(read.0, "HTTPS://EXAMPLE.COM/2026/file.cia?x=1");
}
