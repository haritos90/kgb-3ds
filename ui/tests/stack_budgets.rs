//! Bounded-stack host tests for picture decoding and QR scanning.

#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use qrcodegen::{QrCode, QrCodeEcc, QrSegment, Version};
use ui::palette::MATTE;
use ui::picture::{self, Scale};
use ui::qr::{Grey, Polarity, Scanner};
use ui::screens::COVER_SIZE;

#[cfg(not(debug_assertions))]
const PICTURE_STACK: usize = 128 * 1024;
#[cfg(debug_assertions)]
const PICTURE_STACK: usize = 256 * 1024;

#[cfg(not(debug_assertions))]
const SCAN_STACK: usize = 64 * 1024;
#[cfg(debug_assertions)]
const SCAN_STACK: usize = 128 * 1024;

#[expect(clippy::disallowed_methods, reason = "bounded-stack host test")]
fn on_stack<T: Send + 'static>(stack_bytes: usize, work: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(stack_bytes).spawn(work).unwrap().join().unwrap()
}

fn make_png(width: u32, height: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    let data: Vec<u8> = (0..width * height).flat_map(|i| [(i & 255) as u8, 64, 192, 255]).collect();
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&data).unwrap();
    writer.finish().unwrap();
    out
}

fn make_gif(width: u16, height: u16) -> Vec<u8> {
    let mut out = Vec::new();
    let palette = [255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
    let mut encoder = gif::Encoder::new(&mut out, width, height, &palette).unwrap();
    let mut frame = gif::Frame { width, height, ..gif::Frame::default() };
    frame.buffer = vec![1; usize::from(width) * usize::from(height)].into();
    encoder.write_frame(&frame).unwrap();
    drop(encoder);
    out
}

fn make_bmp(width: u32, height: u32) -> Vec<u8> {
    let mut file = b"BM".to_vec();
    file.extend([0; 8]);
    file.extend(54u32.to_le_bytes());
    file.extend(40u32.to_le_bytes());
    file.extend(width.to_le_bytes());
    file.extend(height.to_le_bytes());
    file.extend([1, 0, 24, 0]);
    file.extend([0; 24]);
    let pad = (width * 3).next_multiple_of(4) - width * 3;
    for y in 0..height {
        for x in 0..width {
            file.extend([(x & 255) as u8, (y & 255) as u8, 128]);
        }
        file.extend(std::iter::repeat_n(0, pad as usize));
    }
    file
}

fn packed_bits(parts: &[(u32, u32)]) -> Vec<u8> {
    let mut bits: Vec<bool> =
        parts.iter().flat_map(|&(value, count)| (0..count).rev().map(move |i| value >> i & 1 == 1)).collect();
    bits.resize(bits.len().next_multiple_of(8), true);
    bits.chunks(8).map(|byte| byte.iter().fold(0, |acc, bit| acc << 1 | u8::from(*bit))).collect()
}

fn jpeg_segment(marker: u8, body: &[u8]) -> Vec<u8> {
    let length = u16::try_from(body.len() + 2).unwrap().to_be_bytes();
    [&[0xFF, marker], length.as_slice(), body].concat()
}

fn make_jpeg(level: u8) -> Vec<u8> {
    let table = |class: u8, symbols: &[u8], counts: &[u8]| {
        let counts = counts.iter().copied().chain(std::iter::repeat(0)).take(16);
        jpeg_segment(0xC4, &[class].into_iter().chain(counts).chain(symbols.iter().copied()).collect::<Vec<u8>>())
    };
    let quant = [vec![0u8; 1], vec![8u8; 64]].concat();
    let frame = [8, 0, 8, 0, 8, 3, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0];
    let diff = u32::from(level.wrapping_sub(128)) & 0x7F;
    let scan = packed_bits(&[(0b10, 2), (diff, 7), (0, 1), (0, 2), (0, 2)]);
    [
        vec![0xFF, 0xD8],
        jpeg_segment(0xDB, &quant),
        jpeg_segment(0xC0, &frame),
        table(0x00, &[0, 7], &[1, 1]),
        table(0x10, &[0], &[1]),
        jpeg_segment(0xDA, &[3, 1, 0, 2, 0, 3, 0, 0, 63, 0]),
        scan,
        vec![0xFF, 0xD9],
    ]
    .concat()
}

#[test]
fn picture_decoders_fit_on_bounded_stack() {
    let png_bytes = make_png(64, 48);
    let cover_png_bytes = make_png(160, 120);
    let jpeg_bytes = make_jpeg(220);
    let gif_bytes = make_gif(32, 24);
    let bmp_bytes = make_bmp(48, 32);

    on_stack(PICTURE_STACK, move || {
        let png = picture::decode(&png_bytes, MATTE).unwrap();
        assert_eq!((png.width, png.height), (64, 48));
        assert_eq!(png.scaled(400, 240, Scale::Real, MATTE).len(), 400 * 240);

        let jpeg = picture::decode(&jpeg_bytes, MATTE).unwrap();
        assert_eq!((jpeg.width, jpeg.height), (8, 8));

        let side = COVER_SIZE as usize;
        let cover_png = picture::decode_cover(&cover_png_bytes, side, MATTE).unwrap();
        assert_eq!((cover_png.width, cover_png.height), (side, 57));

        let cover_jpeg = picture::decode_cover(&jpeg_bytes, side, MATTE).unwrap();
        assert_eq!((cover_jpeg.width, cover_jpeg.height), (side, side));

        let gif = picture::decode(&gif_bytes, MATTE).unwrap();
        assert_eq!((gif.width, gif.height), (32, 24));

        let bmp = picture::decode(&bmp_bytes, MATTE).unwrap();
        assert_eq!((bmp.width, bmp.height), (48, 32));
    });
}

fn render_qr_frame(text: &str, version: u8, width: usize, height: usize, scale: usize) -> Vec<u8> {
    let ver = Version::new(version);
    let segments = QrSegment::make_segments(text);
    let code = QrCode::encode_segments_advanced(&segments, QrCodeEcc::Medium, ver, ver, None, false).unwrap();
    let side = code.size() as usize;
    let drawn = side * scale;
    let (left, top) = ((width - drawn) / 2, (height - drawn) / 2);
    let mut pixels = vec![240u8; width * height];
    for row in 0..side {
        for col in 0..side {
            if !code.get_module(col as i32, row as i32) {
                continue;
            }
            for dy in 0..scale {
                let y = top + row * scale + dy;
                let start = y * width + left + col * scale;
                pixels[start..start + scale].fill(16);
            }
        }
    }
    pixels
}

#[test]
fn qr_scanner_fits_on_bounded_stack() {
    let expected = "https://example.com/files/stack-budget-test/version-seven-package.cia";
    let pixels = render_qr_frame(expected, 7, 400, 240, 4);
    on_stack(SCAN_STACK, move || {
        let mut scanner = Scanner::new(400, 240);
        let grey = Grey { pixels: &pixels, width: 400, height: 240 };
        let found = scanner.scan(grey, Polarity::DarkOnLight).unwrap();
        assert_eq!(found.version, 7);
        assert_eq!(found.text, expected);
    });
}
