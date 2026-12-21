//! DER elements read one by one; any fault refuses.

use der::{Decode, Header, Reader, SliceReader};

use super::refusal::{MALFORMED, Refusal};

pub(super) const BOOLEAN: u8 = 0x01;
pub(super) const INTEGER: u8 = 0x02;
pub(super) const BIT_STRING: u8 = 0x03;
pub(super) const OCTET_STRING: u8 = 0x04;
pub(super) const OBJECT_ID: u8 = 0x06;
pub(super) const UTC_TIME: u8 = 0x17;
pub(super) const GENERALIZED_TIME: u8 = 0x18;
pub(super) const SEQUENCE: u8 = 0x30;
/// Context-specific tags: explicit `[0]` and `[3]`, implicit `[1]` and `[2]`.
pub(super) const EXPLICIT_0: u8 = 0xA0;
pub(super) const EXPLICIT_3: u8 = 0xA3;
pub(super) const IMPLICIT_1: u8 = 0x81;
pub(super) const IMPLICIT_2: u8 = 0x82;
/// The class bits of a tag, and the context-specific class.
const CLASS_MASK: u8 = 0xC0;
const CONTEXT_CLASS: u8 = 0x80;

/// One element: its tag, its value, and all its bytes.
#[derive(Clone, Copy, Debug)]
pub(super) struct Element<'a> {
    pub tag: u8,
    pub value: &'a [u8],
    pub whole: &'a [u8],
}

impl Element<'_> {
    #[optimize(size)]
    pub fn is_context_specific(&self) -> bool {
        self.tag & CLASS_MASK == CONTEXT_CLASS
    }
}

/// Reads the elements of one buffer in order.
pub(super) struct Cursor<'a> {
    bytes: &'a [u8],
    reader: SliceReader<'a>,
    is_broken: bool,
}

impl<'a> Cursor<'a> {
    #[optimize(size)]
    pub fn new(bytes: &'a [u8]) -> Result<Cursor<'a>, Refusal> {
        Ok(Cursor { bytes, reader: SliceReader::new(bytes)?, is_broken: false })
    }

    #[optimize(size)]
    pub fn is_empty(&self) -> bool {
        self.reader.is_finished()
    }

    /// The next element, whatever its tag.
    #[optimize(size)]
    pub fn element(&mut self) -> Result<Element<'a>, Refusal> {
        let start = self.offset()?;
        let header = Header::decode(&mut self.reader)?;
        let value = self.reader.read_slice(header.length)?;
        let whole = self.bytes.get(start..self.offset()?).ok_or(MALFORMED)?;
        Ok(Element { tag: header.tag.into(), value, whole })
    }

    #[optimize(size)]
    fn offset(&self) -> Result<usize, Refusal> {
        Ok(usize::try_from(self.reader.position())?)
    }

    /// The next element, which must carry `tag`.
    #[optimize(size)]
    pub fn read(&mut self, tag: u8) -> Result<Element<'a>, Refusal> {
        let element = self.element()?;
        if element.tag == tag { Ok(element) } else { Err(MALFORMED) }
    }

    /// The next element if it carries `tag`.
    #[optimize(size)]
    pub fn read_if(&mut self, tag: u8) -> Result<Option<Element<'a>>, Refusal> {
        if self.reader.peek_byte() == Some(tag) { self.read(tag).map(Some) } else { Ok(None) }
    }

    /// Ends the reading; bytes left over refuse.
    #[optimize(size)]
    pub fn finish(&self) -> Result<(), Refusal> {
        if self.is_empty() { Ok(()) } else { Err(MALFORMED) }
    }
}

impl<'a> Iterator for Cursor<'a> {
    type Item = Result<Element<'a>, Refusal>;

    #[optimize(size)]
    fn next(&mut self) -> Option<Self::Item> {
        if self.is_broken || self.is_empty() {
            return None;
        }
        let element = self.element();
        self.is_broken = element.is_err();
        Some(element)
    }
}

/// The one element `bytes` holds, which must carry `tag`.
#[optimize(size)]
pub(super) fn only(bytes: &[u8], tag: u8) -> Result<Element<'_>, Refusal> {
    let mut cursor = Cursor::new(bytes)?;
    let element = cursor.read(tag)?;
    cursor.finish()?;
    Ok(element)
}

/// A BIT STRING value's bytes; it must fill whole bytes.
#[optimize(size)]
pub(super) fn whole_bytes(value: &[u8]) -> Result<&[u8], Refusal> {
    match value.split_first() {
        Some((0, bytes)) => Ok(bytes),
        _ => Err(MALFORMED),
    }
}
