//! The DNS message format, shared by lookups and Bonjour.

use crate::bytes::u16_be;

pub const HEADER_BYTES: usize = 12;
pub const TYPE_A: u16 = 1;
pub const TYPE_PTR: u16 = 12;
pub const TYPE_TXT: u16 = 16;
pub const TYPE_SRV: u16 = 33;
pub const TYPE_NSEC: u16 = 47;
/// A question for every type.
pub const TYPE_ANY: u16 = 255;
pub const CLASS_IN: u16 = 1;
/// In questions asks for unicast; in records flushes caches.
pub const CLASS_TOP_BIT: u16 = 0x8000;
pub const IS_RESPONSE: u16 = 0x8000;
pub const IS_AUTHORITATIVE: u16 = 0x0400;
pub const ASK_RECURSION: u16 = 0x0100;
/// The response bit and opcode, clear in a plain query.
pub const QUERY_KIND_MASK: u16 = 0xF800;
pub const RESULT_MASK: u16 = 0x000F;
pub const MAX_LABEL_BYTES: usize = 63;
/// A length byte with these bits set starts a pointer.
const POINTER: u8 = 0xC0;
/// The longest name, its lengths and its end counted.
const MAX_NAME_BYTES: usize = 255;
/// Labels and jumps followed in one name.
const MAX_NAME_STEPS: usize = 64;
/// Type and class.
const QUESTION_FIXED_BYTES: usize = 4;
/// Type, class, time to live and data length.
const RECORD_FIXED_BYTES: usize = 10;

/// The counts and flags every message starts with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Header {
    pub id: u16,
    pub flags: u16,
    pub questions: u16,
    pub answers: u16,
    pub authorities: u16,
    pub additionals: u16,
}

impl Header {
    pub fn read(message: &[u8]) -> Option<Header> {
        let word = |at| u16_be(message, at);
        Some(Header {
            id: word(0)?,
            flags: word(2)?,
            questions: word(4)?,
            answers: word(6)?,
            authorities: word(8)?,
            additionals: word(10)?,
        })
    }

    pub fn put(&self, buffer: &mut Vec<u8>) {
        for word in [self.id, self.flags, self.questions, self.answers, self.authorities, self.additionals] {
            buffer.extend(word.to_be_bytes());
        }
    }

    pub fn is_response(&self) -> bool {
        self.flags & IS_RESPONSE != 0
    }

    /// Records in every section after the questions.
    pub fn records(&self) -> usize {
        usize::from(self.answers) + usize::from(self.authorities) + usize::from(self.additionals)
    }
}

/// A name in a message, read through its pointers.
#[derive(Clone, Copy)]
pub struct Name<'a> {
    message: &'a [u8],
    start: usize,
    /// Where what follows the name starts.
    pub end: usize,
}

impl<'a> Name<'a> {
    pub fn labels(self) -> Labels<'a> {
        Labels { message: self.message, at: self.start, steps: MAX_NAME_STEPS }
    }

    /// Whether it spells `dotted`, whatever the case.
    pub fn is(self, dotted: &str) -> bool {
        let mut wanted = dotted.split('.');
        self.labels().all(|label| wanted.next().is_some_and(|w| w.as_bytes().eq_ignore_ascii_case(label)))
            && wanted.next().is_none()
    }
}

/// The labels of a name, first to last.
pub struct Labels<'a> {
    message: &'a [u8],
    at: usize,
    steps: usize,
}

impl<'a> Iterator for Labels<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<&'a [u8]> {
        loop {
            self.steps = self.steps.checked_sub(1)?;
            let length = *self.message.get(self.at)?;
            if length & POINTER == POINTER {
                let low = *self.message.get(self.at + 1)?;
                self.at = usize::from(u16::from_be_bytes([length & !POINTER, low]));
                continue;
            }
            if length == 0 || length & POINTER != 0 {
                return None;
            }
            let label = self.message.get(self.at + 1..self.at + 1 + usize::from(length))?;
            self.at += 1 + usize::from(length);
            return Some(label);
        }
    }
}

/// The offset after the name at `at`; none if damaged.
fn name_end(message: &[u8], mut at: usize) -> Option<usize> {
    let (mut end, mut spelled) = (None, 1);
    for _ in 0..MAX_NAME_STEPS {
        let length = *message.get(at)?;
        if length & POINTER == POINTER {
            let low = *message.get(at + 1)?;
            end.get_or_insert(at + 2);
            at = usize::from(u16::from_be_bytes([length & !POINTER, low]));
        } else if length == 0 {
            return Some(end.unwrap_or(at + 1));
        } else if length & POINTER != 0 {
            return None;
        } else {
            at += 1 + usize::from(length);
            spelled += 1 + usize::from(length);
            if spelled > MAX_NAME_BYTES {
                return None;
            }
        }
    }
    None
}

/// The name at `at`; none if it is damaged.
pub fn name_at(message: &[u8], at: usize) -> Option<Name<'_>> {
    name_end(message, at).map(|end| Name { message, start: at, end })
}

/// One question of a message.
pub struct Question<'a> {
    pub name: Name<'a>,
    pub kind: u16,
    pub class: u16,
    /// Where the next part starts.
    pub end: usize,
}

pub fn question_at(message: &[u8], at: usize) -> Option<Question<'_>> {
    let name = name_at(message, at)?;
    let at = name.end;
    let (kind, class) = (u16_be(message, at)?, u16_be(message, at + 2)?);
    Some(Question { name, kind, class, end: at + QUESTION_FIXED_BYTES })
}

/// One resource record of a message.
pub struct Record<'a> {
    pub name: Name<'a>,
    pub kind: u16,
    pub class: u16,
    /// Where its data starts in the message.
    pub data_at: usize,
    pub data: &'a [u8],
    /// Where the next record starts.
    pub end: usize,
}

pub fn record_at(message: &[u8], at: usize) -> Option<Record<'_>> {
    let name = name_at(message, at)?;
    let at = name.end;
    let (kind, class, length) = (u16_be(message, at)?, u16_be(message, at + 2)?, u16_be(message, at + 8)?);
    let data_at = at + RECORD_FIXED_BYTES;
    let end = data_at + usize::from(length);
    Some(Record { name, kind, class, data_at, data: message.get(data_at..end)?, end })
}

/// Writes `dotted` as length-prefixed labels.
pub fn put_name(buffer: &mut Vec<u8>, dotted: &str) {
    put_labels(buffer, dotted.split('.').map(str::as_bytes));
}

pub fn put_labels<'a>(buffer: &mut Vec<u8>, labels: impl Iterator<Item = &'a [u8]>) {
    for label in labels {
        buffer.push(label.len() as u8);
        buffer.extend_from_slice(label);
    }
    buffer.push(0);
}

pub fn put_question(buffer: &mut Vec<u8>, dotted: &str, kind: u16, class: u16) {
    put_name(buffer, dotted);
    buffer.extend(kind.to_be_bytes());
    buffer.extend(class.to_be_bytes());
}

/// What a record says, before its data.
pub struct RecordHead<'a> {
    pub name: &'a str,
    pub kind: u16,
    pub class: u16,
    pub ttl_secs: u32,
}

/// Writes a record; `put_data` appends its data.
pub fn put_record(buffer: &mut Vec<u8>, head: &RecordHead, put_data: impl FnOnce(&mut Vec<u8>)) {
    put_name(buffer, head.name);
    buffer.extend(head.kind.to_be_bytes());
    buffer.extend(head.class.to_be_bytes());
    buffer.extend(head.ttl_secs.to_be_bytes());
    let at = buffer.len();
    buffer.extend([0, 0]);
    put_data(buffer);
    let length = (buffer.len() - at - 2) as u16;
    buffer[at..at + 2].copy_from_slice(&length.to_be_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_pointers_and_stop_at_loops() {
        let mut message = vec![0; HEADER_BYTES];
        put_name(&mut message, "PhOtO.local");
        message.extend([0xC0, 18, 0xC0, 27]);
        let name = name_at(&message, HEADER_BYTES).unwrap();
        assert!(name.is("photo.local") && !name.is("photo") && !name.is("photo.local.x"));
        assert_eq!(name.end, 25);
        let pointed = name_at(&message, 25).unwrap();
        assert_eq!((pointed.labels().collect::<Vec<_>>(), pointed.end), (vec![&b"local"[..]], 27));
        assert!(name_at(&message, 27).is_none());
        assert!(name_at(&[0x40, 0], 0).is_none() && name_at(&[3, b'a'], 0).is_none());
    }

    #[test]
    fn records_round_trip() {
        let mut message = Vec::new();
        Header { id: 7, flags: IS_RESPONSE, answers: 1, ..Header::default() }.put(&mut message);
        let head = RecordHead { name: "a.local", kind: TYPE_A, class: CLASS_IN, ttl_secs: 120 };
        put_record(&mut message, &head, |data| data.extend([10, 0, 0, 1]));
        let header = Header::read(&message).unwrap();
        assert!(header.is_response() && header.records() == 1 && header.id == 7);
        let record = record_at(&message, HEADER_BYTES).unwrap();
        assert!(record.name.is("A.Local") && record.kind == TYPE_A && record.class == CLASS_IN);
        assert_eq!((record.data, record.end), (&[10, 0, 0, 1][..], message.len()));
        assert!(record_at(&message[..message.len() - 1], HEADER_BYTES).is_none());
    }
}
