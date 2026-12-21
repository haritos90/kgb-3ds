//! The data bit stream: segments of numbers, letters and bytes.

use super::tables::count_bits;
use super::{Fault, Refusal};

const MODE_BITS: u32 = 4;
const END: u32 = 0b0000;
const NUMERIC: u32 = 0b0001;
const ALPHANUMERIC: u32 = 0b0010;
const STRUCTURED_APPEND: u32 = 0b0011;
const BYTE: u32 = 0b0100;
const FNC1_FIRST: u32 = 0b0101;
const ECI: u32 = 0b0111;
const KANJI: u32 = 0b1000;
const FNC1_SECOND: u32 = 0b1001;
/// China's GB 18030 extension.
const HANZI: u32 = 0b1101;
const NUMERIC_COUNT_BITS: [u32; 3] = [10, 12, 14];
const ALPHANUMERIC_COUNT_BITS: [u32; 3] = [9, 11, 13];
const BYTE_COUNT_BITS: [u32; 3] = [8, 16, 16];
const ALPHABET: &[u8; 45] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:";
/// ECI numbers read as UTF-8, and as ISO 8859-1.
const ECI_UTF8: [u32; 2] = [26, 27];
const ECI_LATIN1: [u32; 2] = [1, 3];
/// Digits in a numeric group, and the bits each takes.
const DIGIT_GROUPS: [(usize, u32); 3] = [(3, 10), (2, 7), (1, 4)];
/// Characters in an alphanumeric group and its bits.
const LETTER_GROUPS: [(usize, u32); 2] = [(2, 11), (1, 6)];
/// Latin-1 bytes from here take two bytes in UTF-8.
const LATIN1_WIDE: u8 = 0x80;

/// Reads bits from the top of each byte.
struct BitReader<'a> {
    data: &'a [u8],
    at: usize,
}

impl BitReader<'_> {
    fn left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.at)
    }

    fn take(&mut self, count: u32) -> Result<u32, Fault> {
        if count as usize > self.left() {
            return Err(Fault::Unreadable);
        }
        let value = (0..count).fold(0, |value, _| {
            let bit = self.data[self.at / 8] >> (7 - self.at % 8) & 1;
            self.at += 1;
            value << 1 | u32::from(bit)
        });
        Ok(value)
    }
}

/// Text written into a fixed buffer.
struct Writer<'a> {
    out: &'a mut [u8],
    length: usize,
}

impl Writer<'_> {
    fn push(&mut self, byte: u8) -> Result<(), Fault> {
        let slot = self.out.get_mut(self.length).ok_or(Fault::Unreadable)?;
        *slot = byte;
        self.length += 1;
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Charset {
    Utf8,
    Latin1,
}

/// Decodes the stream into UTF-8 in `out`; gives its length.
pub fn text(data: &[u8], version: u8, out: &mut [u8]) -> Result<usize, Fault> {
    let mut bits = BitReader { data, at: 0 };
    let mut writer = Writer { out, length: 0 };
    let mut charset = Charset::Utf8;
    while bits.left() >= MODE_BITS as usize {
        match bits.take(MODE_BITS)? {
            END => break,
            NUMERIC => digits(&mut bits, &mut writer, version)?,
            ALPHANUMERIC => letters(&mut bits, &mut writer, version)?,
            BYTE => bytes(&mut bits, &mut writer, version, charset)?,
            ECI => charset = assignment(&mut bits)?,
            KANJI => return Err(Fault::Refused(Refusal::Kanji)),
            HANZI => return Err(Fault::Refused(Refusal::Hanzi)),
            STRUCTURED_APPEND => return Err(Fault::Refused(Refusal::StructuredAppend)),
            FNC1_FIRST | FNC1_SECOND => return Err(Fault::Refused(Refusal::Fnc1)),
            _ => return Err(Fault::Unreadable),
        }
    }
    let length = writer.length;
    std::str::from_utf8(&writer.out[..length]).map_err(|_| Fault::Refused(Refusal::NotUtf8))?;
    Ok(length)
}

fn digits(bits: &mut BitReader, writer: &mut Writer, version: u8) -> Result<(), Fault> {
    let mut left = bits.take(count_bits(version, NUMERIC_COUNT_BITS))? as usize;
    while left > 0 {
        let (count, width) = DIGIT_GROUPS.into_iter().find(|(count, _)| left >= *count).unwrap_or((1, 4));
        let value = bits.take(width)?;
        if value >= 10u32.pow(count as u32) {
            return Err(Fault::Unreadable);
        }
        for place in (0..count as u32).rev() {
            writer.push(b'0' + (value / 10u32.pow(place) % 10) as u8)?;
        }
        left -= count;
    }
    Ok(())
}

fn letters(bits: &mut BitReader, writer: &mut Writer, version: u8) -> Result<(), Fault> {
    let base = ALPHABET.len() as u32;
    let mut left = bits.take(count_bits(version, ALPHANUMERIC_COUNT_BITS))? as usize;
    while left > 0 {
        let (count, width) = LETTER_GROUPS.into_iter().find(|(count, _)| left >= *count).unwrap_or((1, 6));
        let value = bits.take(width)?;
        if value >= base.pow(count as u32) {
            return Err(Fault::Unreadable);
        }
        for place in (0..count as u32).rev() {
            writer.push(ALPHABET[(value / base.pow(place) % base) as usize])?;
        }
        left -= count;
    }
    Ok(())
}

fn bytes(bits: &mut BitReader, writer: &mut Writer, version: u8, charset: Charset) -> Result<(), Fault> {
    let count = bits.take(count_bits(version, BYTE_COUNT_BITS))?;
    for _ in 0..count {
        let byte = bits.take(8)? as u8;
        if charset == Charset::Latin1 && byte >= LATIN1_WIDE {
            let mut wide = [0; 2];
            char::from(byte).encode_utf8(&mut wide);
            wide.into_iter().try_for_each(|part| writer.push(part))?;
        } else {
            writer.push(byte)?;
        }
    }
    Ok(())
}

/// An ECI header: one to three bytes, by leading bits.
fn assignment(bits: &mut BitReader) -> Result<Charset, Fault> {
    let first = bits.take(8)?;
    let value = match (first as u8).leading_ones() {
        0 => first,
        1 => (first & 0x3F) << 8 | bits.take(8)?,
        2 => (first & 0x1F) << 16 | bits.take(16)?,
        _ => return Err(Fault::Unreadable),
    };
    if ECI_UTF8.contains(&value) {
        Ok(Charset::Utf8)
    } else if ECI_LATIN1.contains(&value) {
        Ok(Charset::Latin1)
    } else {
        Err(Fault::Refused(Refusal::Eci(value)))
    }
}
