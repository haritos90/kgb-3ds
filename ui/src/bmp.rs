//! Pictures saved as 24-bit BMP files.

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

/// The whole file of `picture`, the bottom row first.
pub fn encode(picture: &Picture) -> Vec<u8> {
    let padding = [0; ROW_ALIGN - 1];
    let pad = stride(picture.width) - picture.width * PIXEL_BYTES;
    let mut file = header(picture);
    file.reserve(pixel_bytes(picture) as usize);
    for row in picture.rows().rev() {
        for pixel in row {
            let (red, green, blue) = unpack(*pixel);
            file.extend_from_slice(&[blue as u8, green as u8, red as u8]);
        }
        file.extend_from_slice(&padding[..pad]);
    }
    file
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
        Picture::from_screens(&top, &Canvas::new(width, 0), 0)
    }

    #[test]
    fn reads_back_as_it_was_written() {
        // Three pixels make nine bytes, padded to twelve.
        for (width, height) in [(3, 2), (4, 3), (400, 480)] {
            let picture = picture(width, height);
            let file = encode(&picture);
            assert_eq!(file.len() as u64, file_bytes(&picture), "{width} by {height}");
            assert_eq!(decode(&file, 0).unwrap(), picture, "{width} by {height}");
        }
        let file = encode(&picture(3, 2));
        assert_eq!(file.len(), 54 + 2 * 12);
        assert_eq!(&file[28..30], &24u16.to_le_bytes());
    }
}
