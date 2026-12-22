//! Pictures saved as 24-bit BMP files.

use std::io;

use crate::canvas::unpack;
use crate::picture::Picture;

/// The file header and the info header.
const HEADER_BYTES: u32 = 54;
const INFO_HEADER_BYTES: u32 = 40;
const PLANES: u16 = 1;
const BITS_PER_PIXEL: u16 = 24;
const PIXEL_BYTES: usize = 3;
/// Rows are padded to this many bytes.
const ROW_ALIGN: usize = 4;
/// The compression field for plain pixels.
const UNCOMPRESSED: u32 = 0;
/// About 72 pixels to the inch.
const PIXELS_PER_METRE: u32 = 2835;
/// The most rows held in memory to be written.
const STRIP_ROWS: usize = 32;

fn stride(width: usize) -> usize {
    (width * PIXEL_BYTES).next_multiple_of(ROW_ALIGN)
}

fn pixel_bytes(picture: &Picture) -> u32 {
    (stride(picture.width) * picture.height) as u32
}

/// The size of the file `picture` makes.
pub fn file_bytes(picture: &Picture) -> u64 {
    u64::from(HEADER_BYTES + pixel_bytes(picture))
}

fn header(picture: &Picture) -> Vec<u8> {
    let size = [picture.width as u32, picture.height as u32];
    let file = [HEADER_BYTES + pixel_bytes(picture), 0, HEADER_BYTES, INFO_HEADER_BYTES];
    // No palette, so no colours counted.
    let info = [UNCOMPRESSED, pixel_bytes(picture), PIXELS_PER_METRE, PIXELS_PER_METRE, 0, 0];
    let words = |words: &[u32]| words.iter().flat_map(|word| word.to_le_bytes()).collect::<Vec<u8>>();
    let layout = [PLANES, BITS_PER_PIXEL].iter().flat_map(|half| half.to_le_bytes()).collect();
    [b"BM".to_vec(), words(&file), words(&size), layout, words(&info)].concat()
}

/// Gives `write` the file of `picture` in strips, bottom first.
pub fn write(picture: &Picture, mut write: impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
    let padding = [0; ROW_ALIGN - 1];
    let pad = stride(picture.width) - picture.width * PIXEL_BYTES;
    let mut strip = Vec::new();
    strip.try_reserve_exact(HEADER_BYTES as usize + STRIP_ROWS * stride(picture.width))?;
    strip.extend_from_slice(&header(picture));
    let mut rows = picture.rows().rev().peekable();
    while rows.peek().is_some() {
        for row in rows.by_ref().take(STRIP_ROWS) {
            for pixel in row {
                let (red, green, blue) = unpack(*pixel);
                strip.extend_from_slice(&[blue as u8, green as u8, red as u8]);
            }
            strip.extend_from_slice(&padding[..pad]);
        }
        write(&strip)?;
        strip.clear();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Canvas;
    use crate::picture::decode;

    /// Two corners marked in red and green.
    fn picture(width: i32, height: i32) -> Picture {
        let mut top = Canvas::new(width, height);
        top.clear(0x336699);
        top.rect(0, 0, 1, 1, 0xFF0000);
        top.rect(width - 1, height - 1, 1, 1, 0x00FF00);
        Picture::from_screens(&top, &Canvas::new(width, 0), 0).unwrap()
    }

    /// The file, and the longest block it was written in.
    fn written(picture: &Picture) -> (Vec<u8>, usize) {
        let (mut file, mut longest) = (Vec::new(), 0);
        write(picture, |strip| {
            file.extend_from_slice(strip);
            longest = longest.max(strip.len());
            Ok(())
        })
        .unwrap();
        (file, longest)
    }

    #[test]
    fn reads_back_as_it_was_written() {
        // Three pixels make nine bytes, padded to twelve.
        for (width, height) in [(3, 2), (4, 3), (400, 480)] {
            let picture = picture(width, height);
            let (file, longest) = written(&picture);
            assert_eq!(file.len() as u64, file_bytes(&picture), "{width} by {height}");
            assert_eq!(decode(&file, 0).unwrap(), picture, "{width} by {height}");
            assert!(longest <= 54 + 32 * 1200, "{longest} bytes in one block");
        }
        let (file, _) = written(&picture(3, 2));
        assert_eq!(file.len(), 54 + 2 * 12);
        assert_eq!(&file[28..30], &24u16.to_le_bytes());
    }
}
