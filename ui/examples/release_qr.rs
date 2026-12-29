//! Renders a release URL as a deterministic QR PNG.

use std::io;

use png::{BitDepth, ColorType, Encoder};
use qrcodegen::{QrCode, QrCodeEcc};

/// Quiet zone width in modules on every side.
pub const QUIET_MODULES: usize = 4;
/// Pixels per module along each axis.
pub const MODULE_PIXELS: usize = 8;
const DARK: u8 = 0x00;
const LIGHT: u8 = 0xFF;

/// Encodes `url` into an 8-bit greyscale QR PNG.
pub fn encode_png(url: &str) -> io::Result<Vec<u8>> {
    if url.is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "URL must not be empty"));
    }
    let code = QrCode::encode_text(url, QrCodeEcc::Medium)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "URL too long for QR code"))?;
    let modules =
        usize::try_from(code.size()).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid QR size"))?;
    let side = (modules + 2 * QUIET_MODULES) * MODULE_PIXELS;
    let side_u32 =
        u32::try_from(side).map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "QR image side overflows u32"))?;

    let mut pixels = vec![LIGHT; side * side];
    for my in 0..modules {
        for mx in 0..modules {
            if !code.get_module(mx as i32, my as i32) {
                continue;
            }
            let top = (my + QUIET_MODULES) * MODULE_PIXELS;
            let left = (mx + QUIET_MODULES) * MODULE_PIXELS;
            for row in top..top + MODULE_PIXELS {
                let start = row * side + left;
                pixels[start..start + MODULE_PIXELS].fill(DARK);
            }
        }
    }

    let mut output = Vec::new();
    let mut encoder = Encoder::new(&mut output, side_u32, side_u32);
    encoder.set_color(ColorType::Grayscale);
    encoder.set_depth(BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(io::Error::other)?;
    writer.write_image_data(&pixels).map_err(io::Error::other)?;
    writer.finish().map_err(io::Error::other)?;
    Ok(output)
}

/// Parses CLI arguments and writes the QR PNG.
pub fn run_args(args: impl IntoIterator<Item = String>) -> io::Result<()> {
    let mut arguments = args.into_iter();
    let (Some(url), Some(path), None) = (arguments.next(), arguments.next(), arguments.next()) else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "usage: release_qr <url> <out.png>"));
    };
    let encoded = encode_png(&url)?;
    std::fs::write(&path, encoded)
}

fn main() -> io::Result<()> {
    run_args(std::env::args().skip(1))
}
