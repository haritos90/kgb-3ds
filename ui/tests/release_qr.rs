//! Release QR PNGs decode back to exact release URLs.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

#[path = "../examples/release_qr.rs"]
#[expect(dead_code, reason = "entry point main is unused when tested as module")]
mod release_qr;

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use png::{BitDepth, ColorType, Decoder};
use release_qr::{MODULE_PIXELS, QUIET_MODULES, encode_png, run_args};
use ui::qr::{Grey, Level, Polarity, Scanner};

/// Release download URLs for both package formats.
fn release_urls() -> [(&'static str, String); 2] {
    let version = env!("CARGO_PKG_VERSION");
    let base = format!("https://github.com/haritos90/kgb-3ds/releases/download/v{version}");
    [("kgb-cia-qr.png", format!("{base}/kgb.cia")), ("kgb-3dsx-qr.png", format!("{base}/kgb.3dsx"))]
}

/// Scratch directory cleaned up automatically on drop.
struct ScratchDir(PathBuf);

impl ScratchDir {
    fn new(name: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../target/release-qr-unit")
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Decodes a square 8-bit greyscale PNG and checks borders.
fn decode_and_check_png(bytes: &[u8]) -> (usize, Vec<u8>) {
    let mut reader = Decoder::new(bytes).read_info().unwrap();
    let info = reader.info();
    assert_eq!(info.color_type, ColorType::Grayscale);
    assert_eq!(info.bit_depth, BitDepth::Eight);
    assert!(!info.interlaced);
    assert_eq!(info.width, info.height);
    let side = info.width as usize;
    assert!((200..=1024).contains(&side), "unexpected side {side}");

    let mut pixels = vec![0u8; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut pixels).unwrap();
    pixels.truncate(frame.buffer_size());
    assert_eq!(pixels.len(), side * side);
    assert!(pixels.iter().all(|&pixel| pixel == 0x00 || pixel == 0xFF));

    let border = QUIET_MODULES * MODULE_PIXELS;
    for y in 0..side {
        for x in 0..side {
            let is_border = x < border || y < border || x >= side - border || y >= side - border;
            if is_border {
                assert_eq!(pixels[y * side + x], 0xFF, "quiet zone pixel ({x}, {y}) not white");
            }
        }
    }
    // Top-left finder module sits right inside the border.
    for row in border..border + MODULE_PIXELS {
        for col in border..border + MODULE_PIXELS {
            assert_eq!(pixels[row * side + col], 0x00, "finder corner ({col}, {row}) not black");
        }
    }
    (side, pixels)
}

#[test]
fn release_urls_round_trip_through_png_and_scanner() {
    let dir = ScratchDir::new("round-trip");
    for (file, url) in release_urls() {
        let out = dir.path().join(file);
        run_args([url.clone(), out.to_string_lossy().into_owned()]).unwrap();
        let bytes = std::fs::read(&out).unwrap();
        let (side, pixels) = decode_and_check_png(&bytes);
        let mut scanner = Scanner::new(side, side);
        let grey = Grey { pixels: &pixels, width: side, height: side };
        let decoded = scanner.scan(grey, Polarity::DarkOnLight).unwrap();
        assert_eq!(decoded.text, url);
        assert_eq!(decoded.level, Level::Medium);
    }
}

#[test]
fn two_runs_produce_identical_png_bytes() {
    let dir = ScratchDir::new("determinism");
    for (file, url) in release_urls() {
        let first = dir.path().join(format!("first-{file}"));
        let second = dir.path().join(format!("second-{file}"));
        run_args([url.clone(), first.to_string_lossy().into_owned()]).unwrap();
        run_args([url.clone(), second.to_string_lossy().into_owned()]).unwrap();
        let bytes_first = std::fs::read(&first).unwrap();
        let bytes_second = std::fs::read(&second).unwrap();
        assert_eq!(bytes_first, bytes_second);
        assert_eq!(bytes_first, encode_png(&url).unwrap());
    }
}

#[test]
fn rejects_invalid_arguments_and_empty_url() {
    let missing = run_args(["https://example.com/kgb.cia".to_string()]).unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::InvalidInput);
    let extra = run_args(["a".to_string(), "b".to_string(), "c".to_string()]).unwrap_err();
    assert_eq!(extra.kind(), ErrorKind::InvalidInput);
    let empty = encode_png("").unwrap_err();
    assert_eq!(empty.kind(), ErrorKind::InvalidInput);
}
