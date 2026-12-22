//! Pictures decoded from files and fitted to a screen.

use std::io::Cursor;
use std::num::NonZeroU64;

use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

pub use self::cover::{COVER_MAX_DIM, COVER_MAX_PIXELS, COVER_PROG_MAX_PIXELS, decode_cover};
pub use self::screens::Screens;
pub use self::shrink::Shrink;
pub use self::zoom::{Pan, View, Zoom};
use crate::canvas::{Canvas, mix, pack, unpack};
use crate::lang::Label;

mod cover;
mod screens;
mod shrink;
mod zoom;

/// The most pixels a decoded picture may have.
pub const MAX_PIXELS: usize = 1 << 20;
/// Bilinear weights are out of this many.
const WEIGHT_ONE: u32 = 256;
/// Two weights multiplied, then halved for rounding.
const WEIGHT_SQUARE_BITS: u32 = 16;
const WEIGHT_SQUARE_HALF: u32 = 1 << (WEIGHT_SQUARE_BITS - 1);
/// A GIF palette: its colours and their bytes.
const PALETTE_SIZE: usize = 256;
const RGB_BYTES: usize = 3;
/// A BMP whose header names its channel masks.
const BITFIELDS: u32 = 3;

/// How a picture meets its room.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    /// Its own size; a larger one shrinks to fit.
    #[default]
    Real,
    /// As large as fits, smoothed.
    Fill,
}

impl Scale {
    pub fn toggled(self) -> Scale {
        match self {
            Scale::Real => Scale::Fill,
            Scale::Fill => Scale::Real,
        }
    }
}

/// Whether filling the room enlarges a picture of this size.
pub fn can_fill(width: usize, height: usize, room_w: usize, room_h: usize) -> bool {
    width < room_w && height < room_h
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PictureError {
    Unsupported,
    TooLarge,
    Damaged,
}

impl PictureError {
    pub fn label(self) -> Label {
        match self {
            PictureError::Unsupported => Label::PictureUnsupported,
            PictureError::TooLarge => Label::PictureTooLarge,
            PictureError::Damaged => Label::PictureDamaged,
        }
    }
}

/// RGB565 pixels, row after row from the top.
#[derive(Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pixels: Vec<u16>,
}

/// How a decoder lays out one pixel.
#[derive(Clone, Copy)]
enum Layout {
    Gray,
    GrayAlpha,
    Rgb,
    Rgba,
}

impl Layout {
    fn bytes(self) -> usize {
        match self {
            Layout::Gray => 1,
            Layout::GrayAlpha => 2,
            Layout::Rgb => 3,
            Layout::Rgba => 4,
        }
    }

    /// One pixel as 0xRRGGBB, see-through parts over `background`.
    fn color(self, pixel: &[u8], background: u32) -> u32 {
        let rgb = |red: u8, green: u8, blue: u8| u32::from(red) << 16 | u32::from(green) << 8 | u32::from(blue);
        match (self, pixel) {
            (Layout::Gray, &[value]) => rgb(value, value, value),
            (Layout::GrayAlpha, &[value, alpha]) => mix(background, rgb(value, value, value), u32::from(alpha)),
            (Layout::Rgb, &[red, green, byte]) => rgb(red, green, byte),
            (Layout::Rgba, &[red, green, blue, alpha]) => mix(background, rgb(red, green, blue), u32::from(alpha)),
            _ => background,
        }
    }
}

/// Appends the pixels of `bytes`, laid out as `layout`.
fn add_pixels(pixels: &mut Vec<u16>, layout: Layout, bytes: &[u8], background: u32) {
    pixels.extend(bytes.chunks_exact(layout.bytes()).map(|pixel| pack(layout.color(pixel, background))));
}

fn checked_size(width: usize, height: usize) -> Result<(usize, usize), PictureError> {
    match width.checked_mul(height) {
        Some(0) | None => Err(PictureError::Damaged),
        Some(pixels) if pixels > MAX_PIXELS => Err(PictureError::TooLarge),
        Some(_) => Ok((width, height)),
    }
}

impl Picture {
    /// Builds a picture from RGB565 pixels, if dimensions match.
    pub fn from_pixels(width: usize, height: usize, pixels: Vec<u16>) -> Option<Picture> {
        let total = width.checked_mul(height).filter(|&n| n > 0)?;
        (pixels.len() == total).then_some(Picture { width, height, pixels })
    }

    /// Row-major RGB565 pixels for blitting onto a canvas.
    pub fn pixels(&self) -> &[u16] {
        &self.pixels
    }

    fn from_bytes(
        size: (usize, usize),
        layout: Layout,
        bytes: &[u8],
        background: u32,
    ) -> Result<Picture, PictureError> {
        let mut pixels = Vec::with_capacity(size.0 * size.1);
        add_pixels(&mut pixels, layout, bytes, background);
        Picture::filled(size, pixels)
    }

    /// The picture, unless `pixels` fall short of its size.
    fn filled((width, height): (usize, usize), pixels: Vec<u16>) -> Result<Picture, PictureError> {
        if pixels.len() < width * height {
            return Err(PictureError::Damaged);
        }
        Ok(Picture { width, height, pixels })
    }

    /// The bytes its pixels take.
    pub fn held_bytes(&self) -> usize {
        self.pixels.capacity() * size_of::<u16>()
    }

    fn row(&self, y: usize) -> &[u16] {
        &self.pixels[y * self.width..][..self.width]
    }

    /// Rows from the top, for writing out.
    pub(crate) fn rows(&self) -> std::slice::ChunksExact<'_, u16> {
        self.pixels.chunks_exact(self.width)
    }

    /// Rows of the area it is fitted into.
    pub fn fit(&self, room_w: usize, room_h: usize, background: u32) -> Vec<u16> {
        // The larger of the two ratios, as a fraction.
        let (shrink, by) =
            if self.width * room_h > self.height * room_w { (self.width, room_w) } else { (self.height, room_h) };
        let (shrink, by) = if shrink > by { (shrink, by) } else { (1, 1) };
        let size = Size { width: (self.width * by / shrink).max(1), height: (self.height * by / shrink).max(1) };
        let smaller = Shrink::new(&self.pixels, (self.width, self.height), (size.width, size.height));
        framed(Size { width: room_w, height: room_h }, size, background, |y, line| smaller.row(y, line))
    }

    /// Rows of the area, the picture enlarged to fit, smoothed.
    pub fn fill(&self, room_w: usize, room_h: usize, background: u32) -> Vec<u16> {
        if !can_fill(self.width, self.height, room_w, room_h) {
            return self.fit(room_w, room_h, background);
        }
        let size = if self.width * room_h > self.height * room_w {
            Size { width: room_w, height: self.height * room_w / self.width }
        } else {
            Size { width: self.width * room_h / self.height, height: room_h }
        };
        let columns: Vec<Tap> = (0..size.width).map(|x| Tap::at(x, size.width, self.width)).collect();
        framed(Size { width: room_w, height: room_h }, size, background, |y, line| {
            let rows = Tap::at(y, size.height, self.height);
            let (upper, lower) = (self.row(rows.near), self.row(rows.far));
            let blend = |column: &Tap| {
                let pick = |row: &[u16]| [row[column.near], row[column.far]];
                bilinear([pick(upper), pick(lower)], column.weight, rows.weight)
            };
            line.iter_mut().zip(&columns).for_each(|(slot, column)| *slot = blend(column));
        })
    }

    /// Rows of the area as `scale` has it.
    pub fn scaled(&self, room_w: usize, room_h: usize, scale: Scale, background: u32) -> Vec<u16> {
        match scale {
            Scale::Real => self.fit(room_w, room_h, background),
            Scale::Fill => self.fill(room_w, room_h, background),
        }
    }

    /// Both screens as shown: the top above the bottom, centred.
    pub fn from_screens(top: &Canvas, bottom: &Canvas, background: u32) -> std::io::Result<Picture> {
        let (columns, empty) = (top.w.max(bottom.w), pack(background));
        let pixel = |screen: &Canvas, x: i32, y: i32| {
            let left = (columns - screen.w) / 2;
            if (left..left + screen.w).contains(&x) { screen.pixel(x - left, y) } else { empty }
        };
        let (width, height) = (columns as usize, (top.h + bottom.h) as usize);
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(width * height)?;
        for screen in [top, bottom] {
            pixels.extend((0..screen.h).flat_map(|y| (0..columns).map(move |x| pixel(screen, x, y))));
        }
        Ok(Picture { width, height, pixels })
    }
}

/// A width and a height in pixels.
#[derive(Clone, Copy)]
struct Size {
    width: usize,
    height: usize,
}

/// `size` drawn by `line`, centred on a `background` room.
fn framed(room: Size, size: Size, background: u32, line: impl Fn(usize, &mut [u16])) -> Vec<u16> {
    let (left, top) = ((room.width - size.width) / 2, (room.height - size.height) / 2);
    let mut area = vec![pack(background); room.width * room.height];
    let rows = area.chunks_exact_mut(room.width).skip(top).take(size.height);
    rows.enumerate().for_each(|(y, row)| line(y, &mut row[left..left + size.width]));
    area
}

/// Where an enlarged pixel reads: two neighbours, the second's weight.
struct Tap {
    near: usize,
    far: usize,
    weight: u32,
}

impl Tap {
    /// For pixel `at` of `scaled`, from `full` source pixels.
    fn at(at: usize, scaled: usize, full: usize) -> Tap {
        let one = WEIGHT_ONE as usize;
        // Maps centres onto centres, in 256ths.
        let place = ((2 * at + 1) * full * one / (2 * scaled)).saturating_sub(one / 2);
        let near = (place / one).min(full - 1);
        let weight = if near + 1 < full { (place % one) as u32 } else { 0 };
        Tap { near, far: (near + 1).min(full - 1), weight }
    }
}

/// Two rows of two pixels, mixed by both weights.
fn bilinear(rows: [[u16; 2]; 2], across: u32, down: u32) -> u16 {
    let channels = |pixel: u16| {
        let (red, green, blue) = unpack(pixel);
        [red, green, blue]
    };
    let lerp = |near: u32, far: u32, weight: u32| near * (WEIGHT_ONE - weight) + far * weight;
    let [[top_left, top_right], [bottom_left, bottom_right]] = rows.map(|row| row.map(channels));
    let channel = |i: usize| {
        let mixed = lerp(lerp(top_left[i], top_right[i], across), lerp(bottom_left[i], bottom_right[i], across), down);
        (mixed + WEIGHT_SQUARE_HALF) >> WEIGHT_SQUARE_BITS
    };
    pack(channel(0) << 16 | channel(1) << 8 | channel(2))
}

/// A decoder whose memory is capped for any shown picture.
fn new_png(bytes: &[u8]) -> png::Decoder<&[u8]> {
    let limits = png::Limits { bytes: MAX_PIXELS * Layout::Rgba.bytes() + bytes.len() };
    let mut decoder = png::Decoder::new_with_limits(bytes, limits);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    // A few packed bytes can unpack to a huge profile.
    decoder.set_ignore_iccp_chunk(true);
    decoder
}

fn png_error(error: &png::DecodingError) -> PictureError {
    match error {
        png::DecodingError::LimitsExceeded => PictureError::TooLarge,
        _ => PictureError::Damaged,
    }
}

#[inline(never)]
fn png(bytes: &[u8], background: u32) -> Result<Picture, PictureError> {
    let mut reader = new_png(bytes).read_info().map_err(|error| png_error(&error))?;
    let size = checked_size(reader.info().width as usize, reader.info().height as usize)?;
    let layout = match reader.output_color_type().0 {
        png::ColorType::Grayscale => Layout::Gray,
        png::ColorType::GrayscaleAlpha => Layout::GrayAlpha,
        png::ColorType::Rgb => Layout::Rgb,
        png::ColorType::Rgba => Layout::Rgba,
        png::ColorType::Indexed => return Err(PictureError::Unsupported),
    };
    if reader.info().interlaced {
        // Passes come in pieces: the whole frame first.
        let mut decoded = vec![0; reader.output_buffer_size()];
        let frame = reader.next_frame(&mut decoded).map_err(|_| PictureError::Damaged)?;
        return Picture::from_bytes(size, layout, &decoded[..frame.buffer_size()], background);
    }
    let mut pixels = Vec::with_capacity(size.0 * size.1);
    while let Some(row) = reader.next_row().map_err(|_| PictureError::Damaged)? {
        add_pixels(&mut pixels, layout, row.data(), background);
    }
    Picture::filled(size, pixels)
}

/// Allocates the JPEG decoder off `jpeg`'s stack.
#[inline(never)]
#[expect(clippy::large_unopt_stack_frames, reason = "leaf constructor isolates third-party JPEG decoder allocation")]
fn new_jpeg(bytes: &[u8]) -> Box<JpegDecoder<Cursor<&[u8]>>> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    Box::new(JpegDecoder::new_with_options(Cursor::new(bytes), options))
}

#[inline(never)]
fn jpeg(bytes: &[u8], background: u32) -> Result<Picture, PictureError> {
    let mut decoder = new_jpeg(bytes);
    decoder.decode_headers().map_err(|_| PictureError::Damaged)?;
    let info = decoder.info().ok_or(PictureError::Damaged)?;
    let size = checked_size(usize::from(info.width), usize::from(info.height))?;
    let decoded = decoder.decode().map_err(|_| PictureError::Damaged)?;
    Picture::from_bytes(size, Layout::Rgb, &decoded, background)
}

/// The first frame, placed on the picture's full area.
#[inline(never)]
fn gif(bytes: &[u8], background: u32) -> Result<Picture, PictureError> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::Indexed);
    options
        .set_memory_limit(gif::MemoryLimit::Bytes(NonZeroU64::MIN.saturating_add((MAX_PIXELS + bytes.len()) as u64)));
    let mut decoder = options.read_info(bytes).map_err(|_| PictureError::Damaged)?;
    let (width, height) = checked_size(usize::from(decoder.width()), usize::from(decoder.height()))?;
    let global = decoder.global_palette().unwrap_or_default().to_vec();
    let frame = decoder.next_frame_info().map_err(|_| PictureError::Damaged)?.ok_or(PictureError::Damaged)?.clone();
    let (left, top) = (usize::from(frame.left), usize::from(frame.top));
    let (frame_w, frame_h) = checked_size(usize::from(frame.width), usize::from(frame.height))?;
    if left + frame_w > width || top + frame_h > height {
        return Err(PictureError::Damaged);
    }
    let mut indexes = vec![0; frame_w * frame_h];
    decoder.read_into_buffer(&mut indexes).map_err(|_| PictureError::Damaged)?;
    let palette = frame.palette.as_deref().unwrap_or(&global);
    // A see-through or missing colour shows the background.
    let colors: [u16; PALETTE_SIZE] = std::array::from_fn(|i| {
        let rgb = palette.get(i * RGB_BYTES..(i + 1) * RGB_BYTES).filter(|_| frame.transparent != Some(i as u8));
        rgb.map_or(pack(background), |rgb| pack(Layout::Rgb.color(rgb, background)))
    });
    let mut pixels = vec![pack(background); width * height];
    for (y, row) in indexes.chunks_exact(frame_w).enumerate() {
        let target = &mut pixels[(top + y) * width + left..][..frame_w];
        target.iter_mut().zip(row).for_each(|(slot, index)| *slot = colors[usize::from(*index)]);
    }
    Ok(Picture { width, height, pixels })
}

/// One channel of a masked pixel, scaled to eight bits.
fn channel(mask: u32, pixel: u32) -> u8 {
    let shift = mask.trailing_zeros();
    let top = mask.checked_shr(shift).unwrap_or(0);
    ((pixel & mask) >> shift.min(31)).saturating_mul(255).checked_div(top).unwrap_or(0) as u8
}

/// Uncompressed BMP with 16, 24 or 32 bits a pixel.
#[inline(never)]
fn bmp(bytes: &[u8], background: u32) -> Result<Picture, PictureError> {
    let word = |at: usize| bytes.get(at..at + 4).and_then(|chunk| chunk.try_into().ok()).map(u32::from_le_bytes);
    let field = |at: usize| word(at).ok_or(PictureError::Damaged);
    let (data_at, raw_height) = (field(10)? as usize, field(22)? as i32);
    let (width, height) = checked_size(field(18)? as usize, raw_height.unsigned_abs() as usize)?;
    let (depth, compression) = (field(28)? & 0xFFFF, field(30)?);
    let pixel_bytes = match (depth, compression) {
        (16 | 32, 0 | BITFIELDS) | (24, 0) => (depth / 8) as usize,
        _ => return Err(PictureError::Unsupported),
    };
    // Bit fields name the masks; other 16-bit pixels are 5-5-5.
    let is_masked = compression == BITFIELDS;
    let masks = if is_masked { [field(54)?, field(58)?, field(62)?] } else { [0x7C00, 0x03E0, 0x001F] };
    // Rows are padded to four bytes.
    let stride = (width * pixel_bytes).div_ceil(4) * 4;
    let rows: Vec<&[u8]> = bytes.get(data_at..).unwrap_or_default().chunks_exact(stride).take(height).collect();
    if rows.len() < height {
        return Err(PictureError::Damaged);
    }
    // Blue first; bottom row first unless the height is negative.
    let masked = |pixel: u32| Layout::Rgb.color(&masks.map(|mask| channel(mask, pixel)), background);
    let color = |pixel: &[u8]| match *pixel {
        [low, high] => masked(u32::from(u16::from_le_bytes([low, high]))),
        [b0, b1, b2, b3] if is_masked => masked(u32::from_le_bytes([b0, b1, b2, b3])),
        [byte, green, red] | [byte, green, red, _] => Layout::Rgb.color(&[red, green, byte], background),
        _ => background,
    };
    let row_at = |y: usize| rows[if raw_height < 0 { y } else { height - 1 - y }];
    let line = |y: usize| row_at(y)[..width * pixel_bytes].chunks_exact(pixel_bytes).map(|pixel| pack(color(pixel)));
    let mut pixels = Vec::with_capacity(width * height);
    (0..height).for_each(|y| pixels.extend(line(y)));
    Ok(Picture { width, height, pixels })
}

/// Decodes a BMP, GIF, JPEG, PNG or MPO file.
pub fn decode(bytes: &[u8], background: u32) -> Result<Picture, PictureError> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => png(bytes, background),
        // An MPO begins as a JPEG, the first picture.
        [0xFF, 0xD8, 0xFF, ..] => jpeg(bytes, background),
        [b'G', b'I', b'F', b'8', ..] => gif(bytes, background),
        [b'B', b'M', ..] => bmp(bytes, background),
        _ => Err(PictureError::Unsupported),
    }
}

#[cfg(test)]
mod tests;
