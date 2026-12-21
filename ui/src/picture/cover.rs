//! Bounded album cover decode and aspect-fit scaling.

use super::{Layout, Picture, PictureError, Tap, bilinear, new_jpeg};
use crate::canvas::pack;

/// Maximum cover width or height accepted before decoding.
pub const COVER_MAX_DIM: usize = 3072;
/// Maximum baseline JPEG pixel count (~2048x2048, ~13.5 MiB RGB24).
pub const COVER_MAX_PIXELS: usize = 4_500_000;
/// Maximum progressive JPEG pixel count (~1600x1600, ~15 MiB peak).
pub const COVER_PROG_MAX_PIXELS: usize = 2_621_440;
/// Maximum non-interlaced PNG pixels (streamed row by row).
const COVER_PNG_STREAM_MAX_PIXELS: usize = COVER_MAX_DIM * COVER_MAX_DIM;
/// Maximum full-frame buffer for interlaced PNG covers.
const COVER_INTERLACED_MAX_BYTES: usize = 12 * 1024 * 1024;

/// Decodes and scales cover art to fit inside `side` square.
pub fn decode_cover(bytes: &[u8], side: usize, background: u32) -> Result<Picture, PictureError> {
    if side == 0 {
        return Err(PictureError::Damaged);
    }
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => png_cover(bytes, side, background),
        [0xFF, 0xD8, 0xFF, ..] => jpeg_cover(bytes, side),
        [b'G', b'I', b'F', b'8', ..] | [b'B', b'M', ..] => {
            let full = super::decode(bytes, background)?;
            Ok(scale_picture(&full, side))
        }
        _ => Err(PictureError::Unsupported),
    }
}

/// Aspect-preserving dimensions fitting inside `side` by `side`.
fn fit_size(width: usize, height: usize, side: usize) -> (usize, usize) {
    let (wide, high, bound) = (width as u64, height as u64, side as u64);
    if wide >= high {
        (side, ((high * bound + wide / 2) / wide).clamp(1, bound) as usize)
    } else {
        (((wide * bound + high / 2) / high).clamp(1, bound) as usize, side)
    }
}

/// Validates dimensions against `max_pixels` and `COVER_MAX_DIM`.
fn check_cover_dims(width: usize, height: usize, max_pixels: usize) -> Result<(usize, usize), PictureError> {
    if width == 0 || height == 0 {
        return Err(PictureError::Damaged);
    }
    if width > COVER_MAX_DIM || height > COVER_MAX_DIM {
        return Err(PictureError::TooLarge);
    }
    match width.checked_mul(height) {
        Some(pixels) if pixels <= max_pixels => Ok((width, height)),
        Some(_) => Err(PictureError::TooLarge),
        None => Err(PictureError::Damaged),
    }
}

/// Whether JPEG headers contain a progressive SOF2 (`0xFF 0xC2`) marker.
fn is_progressive_jpeg(bytes: &[u8]) -> bool {
    let mut at = 2usize;
    while at + 1 < bytes.len() {
        while at < bytes.len() && bytes[at] != 0xFF {
            at += 1;
        }
        while at < bytes.len() && bytes[at] == 0xFF {
            at += 1;
        }
        let Some(&marker) = bytes.get(at) else { break };
        at += 1;
        match marker {
            0xC2 | 0xC6 | 0xCA | 0xCE => return true,
            0xC0 | 0xC1 | 0xC3 | 0xDA | 0xD9 => return false,
            0x00 | 0x01 | 0xD0..=0xD8 => {}
            _ => {
                let Some(len_bytes) = bytes.get(at..at + 2) else { break };
                let seg_len = usize::from(u16::from_be_bytes([len_bytes[0], len_bytes[1]]));
                if seg_len < 2 {
                    break;
                }
                at = at.saturating_add(seg_len);
            }
        }
    }
    false
}

/// Decodes a JPEG cover and downscales directly from RGB24.
#[inline(never)]
fn jpeg_cover(bytes: &[u8], side: usize) -> Result<Picture, PictureError> {
    let mut decoder = new_jpeg(bytes);
    decoder.decode_headers().map_err(|_| PictureError::Damaged)?;
    let info = decoder.info().ok_or(PictureError::Damaged)?;
    let max_pixels = if is_progressive_jpeg(bytes) { COVER_PROG_MAX_PIXELS } else { COVER_MAX_PIXELS };
    let (width, height) = check_cover_dims(usize::from(info.width), usize::from(info.height), max_pixels)?;
    let needed = decoder.output_buffer_size().ok_or(PictureError::Damaged)?;
    if needed < width * height * 3 {
        return Err(PictureError::Damaged);
    }
    let mut rgb = Vec::new();
    rgb.try_reserve_exact(needed).map_err(|_| PictureError::TooLarge)?;
    rgb.resize(needed, 0);
    decoder.decode_into(&mut rgb).map_err(|_| PictureError::Damaged)?;
    drop(decoder);
    let (out_w, out_h) = fit_size(width, height, side);
    if out_w <= width && out_h <= height {
        box_downsample_raw(&rgb, (width, height), (out_w, out_h), Layout::Rgb, 0)
    } else {
        let small = Picture::from_bytes((width, height), Layout::Rgb, &rgb[..width * height * 3], 0)?;
        Ok(scale_picture(&small, side))
    }
}

/// Decodes a PNG cover, streaming rows when non-interlaced.
#[inline(never)]
fn png_cover(bytes: &[u8], side: usize, background: u32) -> Result<Picture, PictureError> {
    let mut decoder = png::Decoder::new(bytes);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|_| PictureError::Damaged)?;
    let (width, height) = (reader.info().width as usize, reader.info().height as usize);
    let layout = match reader.output_color_type().0 {
        png::ColorType::Grayscale => Layout::Gray,
        png::ColorType::GrayscaleAlpha => Layout::GrayAlpha,
        png::ColorType::Rgb => Layout::Rgb,
        png::ColorType::Rgba => Layout::Rgba,
        png::ColorType::Indexed => return Err(PictureError::Unsupported),
    };
    if reader.info().interlaced {
        check_cover_dims(width, height, COVER_MAX_PIXELS)?;
        let needed = reader.output_buffer_size();
        if needed > COVER_INTERLACED_MAX_BYTES {
            return Err(PictureError::TooLarge);
        }
        let mut decoded = Vec::new();
        decoded.try_reserve_exact(needed).map_err(|_| PictureError::TooLarge)?;
        decoded.resize(needed, 0);
        let frame = reader.next_frame(&mut decoded).map_err(|_| PictureError::Damaged)?;
        let raw = &decoded[..frame.buffer_size()];
        let (out_w, out_h) = fit_size(width, height, side);
        return if out_w <= width && out_h <= height {
            box_downsample_raw(raw, (width, height), (out_w, out_h), layout, background)
        } else {
            let small = Picture::from_bytes((width, height), layout, raw, background)?;
            Ok(scale_picture(&small, side))
        };
    }
    check_cover_dims(width, height, COVER_PNG_STREAM_MAX_PIXELS)?;
    let (out_w, out_h) = fit_size(width, height, side);
    if out_w <= width && out_h <= height {
        stream_downsample_png(&mut reader, (width, height), (out_w, out_h), layout, background)
    } else {
        let mut pixels = Vec::with_capacity(width * height);
        while let Some(row) = reader.next_row().map_err(|_| PictureError::Damaged)? {
            super::add_pixels(&mut pixels, layout, row.data(), background);
        }
        let small = Picture::filled((width, height), pixels)?;
        Ok(scale_picture(&small, side))
    }
}

/// Streams a non-interlaced PNG row-by-row into a downsampled cover.
fn stream_downsample_png(
    reader: &mut png::Reader<&[u8]>,
    (width, height): (usize, usize),
    (out_w, out_h): (usize, usize),
    layout: Layout,
    background: u32,
) -> Result<Picture, PictureError> {
    let mut pixels = Vec::with_capacity(out_w * out_h);
    let mut sums = vec![[0u32; 3]; out_w];
    let x_spans: Vec<(usize, usize)> = (0..out_w).map(|ox| (ox * width / out_w, (ox + 1) * width / out_w)).collect();
    let stride = layout.bytes();
    let mut oy = 0usize;
    let mut row_count = 0u32;
    let mut next_end = height / out_h;
    for sy in 0..height {
        let row = reader.next_row().map_err(|_| PictureError::Damaged)?.ok_or(PictureError::Damaged)?;
        let data = row.data();
        if data.len() < width * stride {
            return Err(PictureError::Damaged);
        }
        for (sum, &(x0, x1)) in sums.iter_mut().zip(&x_spans) {
            for sx in x0..x1 {
                let rgb = layout.color(&data[sx * stride..(sx + 1) * stride], background);
                sum[0] += (rgb >> 16) & 0xFF;
                sum[1] += (rgb >> 8) & 0xFF;
                sum[2] += rgb & 0xFF;
            }
        }
        row_count += 1;
        if sy + 1 == next_end {
            emit_averaged_row(&mut pixels, &mut sums, &x_spans, row_count);
            row_count = 0;
            oy += 1;
            if oy < out_h {
                next_end = (oy + 1) * height / out_h;
            }
        }
    }
    Picture::filled((out_w, out_h), pixels)
}

/// Box-downsamples an in-memory raw pixel buffer directly to RGB565.
pub(super) fn box_downsample_raw(
    raw: &[u8],
    (width, height): (usize, usize),
    (out_w, out_h): (usize, usize),
    layout: Layout,
    background: u32,
) -> Result<Picture, PictureError> {
    let stride = layout.bytes();
    let row_bytes = width.checked_mul(stride).ok_or(PictureError::Damaged)?;
    let expected = row_bytes.checked_mul(height).ok_or(PictureError::Damaged)?;
    if raw.len() < expected {
        return Err(PictureError::Damaged);
    }
    let x_spans: Vec<(usize, usize)> = (0..out_w).map(|ox| (ox * width / out_w, (ox + 1) * width / out_w)).collect();
    let mut pixels = Vec::with_capacity(out_w * out_h);
    let mut sums = vec![[0u32; 3]; out_w];
    for oy in 0..out_h {
        let (y0, y1) = (oy * height / out_h, (oy + 1) * height / out_h);
        for sy in y0..y1 {
            let row = &raw[sy * row_bytes..(sy + 1) * row_bytes];
            for (sum, &(x0, x1)) in sums.iter_mut().zip(&x_spans) {
                for sx in x0..x1 {
                    let rgb = layout.color(&row[sx * stride..(sx + 1) * stride], background);
                    sum[0] += (rgb >> 16) & 0xFF;
                    sum[1] += (rgb >> 8) & 0xFF;
                    sum[2] += rgb & 0xFF;
                }
            }
        }
        emit_averaged_row(&mut pixels, &mut sums, &x_spans, (y1 - y0) as u32);
    }
    Ok(Picture { width: out_w, height: out_h, pixels })
}

fn emit_averaged_row(pixels: &mut Vec<u16>, sums: &mut [[u32; 3]], x_spans: &[(usize, usize)], row_count: u32) {
    for (sum, &(x0, x1)) in sums.iter_mut().zip(x_spans) {
        let count = row_count * (x1 - x0) as u32;
        let half = count / 2;
        let [red, green, blue] = sum.map(|total| (total + half) / count);
        pixels.push(pack((red << 16) | (green << 8) | blue));
        *sum = [0; 3];
    }
}

/// Scales an existing RGB565 `Picture` to aspect-fit inside `side`.
fn scale_picture(picture: &Picture, side: usize) -> Picture {
    let (out_w, out_h) = fit_size(picture.width, picture.height, side);
    if out_w == picture.width && out_h == picture.height {
        return Picture { width: picture.width, height: picture.height, pixels: picture.pixels.clone() };
    }
    if out_w <= picture.width && out_h <= picture.height {
        let shrunk = super::Shrink::new(&picture.pixels, (picture.width, picture.height), (out_w, out_h));
        return Picture { width: out_w, height: out_h, pixels: shrunk.pixels() };
    }
    let columns: Vec<Tap> = (0..out_w).map(|x| Tap::at(x, out_w, picture.width)).collect();
    let mut pixels = Vec::with_capacity(out_w * out_h);
    for y in 0..out_h {
        let rows = Tap::at(y, out_h, picture.height);
        let (upper, lower) = (picture.row(rows.near), picture.row(rows.far));
        for column in &columns {
            let pick = |row: &[u16]| [row[column.near], row[column.far]];
            pixels.push(bilinear([pick(upper), pick(lower)], column.weight, rows.weight));
        }
    }
    Picture { width: out_w, height: out_h, pixels }
}
