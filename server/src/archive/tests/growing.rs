//! A RAR that takes more than it says.

use rar_codec::{Archive, Error};

use super::*;

/// Bytes one repeat of the packed match gives.
const REPEAT_BYTES: usize = 4097;
/// A file header's flag for a size nobody stated.
const SIZE_UNKNOWN: u64 = 8;

/// Bits, the highest first.
#[derive(Default)]
struct Bits {
    bytes: Vec<u8>,
    count: usize,
}

impl Bits {
    fn put(&mut self, value: u32, width: u32) {
        for at in (0..width).rev() {
            if self.count.is_multiple_of(8) {
                self.bytes.push(0);
            }
            *self.bytes.last_mut().unwrap() |= u8::from(value >> at & 1 == 1) << (7 - self.count % 8);
            self.count += 1;
        }
    }
}

/// The code tables of both formats, by their codes' lengths.
fn put_lengths(bits: &mut Bits, lengths: &[u8]) {
    // Their code: 0, 1, 2, and 19 for many zeros.
    (0..20).for_each(|symbol| bits.put(if matches!(symbol, 0..=2 | 19) { 2 } else { 0 }, 4));
    let mut left = lengths;
    while let [next, rest @ ..] = left {
        let zeros = left.iter().take_while(|length| **length == 0).count().min(138);
        if let Some(more) = u32::try_from(zeros).unwrap().checked_sub(11) {
            bits.put(3, 2);
            bits.put(more, 7);
            left = &left[zeros..];
        } else {
            bits.put(u32::from(*next), 2);
            left = rest;
        }
    }
}

/// The only block of a RAR5 file.
fn block(bits: &Bits) -> Vec<u8> {
    let [low, middle, high, _] = u32::try_from(bits.bytes.len()).unwrap().to_le_bytes();
    let flags = 0xD0 | u8::try_from((bits.count - 1) % 8).unwrap();
    [&[flags, 0x5A ^ flags ^ low ^ middle ^ high, low, middle, high], &bits.bytes[..]].concat()
}

/// An `A`, then a match that is repeated.
fn stream(repeats: usize) -> Vec<u8> {
    // Codes for `A`, a repeat, a match and distance one.
    let mut lengths = [0u8; 306 + 64 + 16 + 44];
    (lengths[65], lengths[257], lengths[305], lengths[306]) = (2, 1, 2, 1);
    let mut bits = Bits::default();
    put_lengths(&mut bits, &lengths);
    bits.put(0b10, 2);
    bits.put(0b11, 2);
    bits.put(0x1FF, 9);
    // Distance one, then the repeats: one zero bit each.
    (0..=repeats).for_each(|_| bits.put(0, 1));
    block(&bits)
}

fn number(mut value: usize) -> Vec<u8> {
    let mut out = Vec::new();
    while value >= 0x80 {
        out.push((value & 0x7F) as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
    out
}

/// A header of `fields`, then `tail`.
fn header(fields: &[usize], tail: &[u8]) -> Vec<u8> {
    let body = [fields.iter().flat_map(|field| number(*field)).collect(), tail.to_vec()].concat();
    let region = [number(body.len()), body].concat();
    [&rar_codec::crc32(&region).to_le_bytes()[..], &region].concat()
}

/// One file, packed as `packed`, that states `stated` bytes.
fn rar5(packed: &[u8], stated: usize, flags: u64) -> Vec<u8> {
    // The fastest method, and a dictionary of 128 KiB.
    let file = [2, 2, packed.len(), usize::try_from(flags).unwrap(), stated, 0, 1 << 7, 0, 1];
    let start = b"Rar!\x1a\x07\x01\x00".to_vec();
    [start, header(&[1, 0, 0], b""), header(&file, b"a"), packed.to_vec(), header(&[5, 0, 0], b"")].concat()
}

/// Why the first file of `bytes` cannot be unpacked.
fn failure(bytes: &[u8]) -> Error {
    let opened = Archive::open(bytes).unwrap();
    opened.extract(&opened.entries()[0]).unwrap_err()
}

#[test]
fn a_rar_stops_at_the_size_it_states() {
    let whole = 1 + 3 * REPEAT_BYTES;
    let (root, fs, state) = card("rar-states", "pack.rar", &rar5(&stream(2), whole, 0));
    extract(&fs, &state, "/pack.rar", Unpack::default(), Reach::Anywhere);
    assert_eq!(std::fs::read(root.join("pack/a")).unwrap(), vec![b'A'; whole], "{}", last(&state));
    // Two kilobytes that would make 64 MB; one byte more.
    for (test, repeats, stated) in [("rar-grows", 16_000, 1), ("rar-one-more", 2, whole - 1)] {
        let bytes = rar5(&stream(repeats), stated, 0);
        assert!(bytes.len() < 2200, "{}", bytes.len());
        assert_eq!(failure(&bytes), Error::Malformed("output exceeds declared size"), "{test}");
        let (root, fs, state) = card(test, "pack.rar", &bytes);
        extract(&fs, &state, "/pack.rar", Unpack::default(), Reach::Anywhere);
        assert!(last(&state).contains("damaged archive"), "{}", last(&state));
        assert!(!root.join("pack/a").exists(), "{test}");
    }
}

#[test]
fn a_rar_that_states_no_size_is_refused() {
    let (root, fs, state) = card("rar-unsized", "pack.rar", &rar5(&stream(16_000), 1, SIZE_UNKNOWN));
    assert_eq!(Failure::of_io(&inspect(&fs, "/pack.rar").unwrap_err()), Failure::ArchiveUnsupported);
    extract(&fs, &state, "/pack.rar", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).contains("unsupported compression"), "{}", last(&state));
    assert!(!root.join("pack").exists());
}

/// A RAR4 of one byte, packed as `packed`.
fn rar4(packed: &[u8]) -> Vec<u8> {
    let block = |body: &[u8]| [&rar_codec::crc32(body).to_le_bytes()[..2], body].concat();
    let [low, high, ..] = u32::try_from(packed.len()).unwrap().to_le_bytes();
    // Its kind, flags, header length, packed and stated size.
    let sizes = [0x74, 0, 0x80, 33, 0, low, high, 0, 0, 1, 0, 0, 0];
    // Unix, no checksum or time, RAR 2.9, normal packing.
    let rest = [3, 0, 0, 0, 0, 0, 0, 0, 0, 29, 0x33, 1, 0, 0, 0, 0, 0, b'a'];
    let main = block(&[0x73, 0, 0, 13, 0, 0, 0, 0, 0, 0, 0]);
    [b"Rar!\x1a\x07\x00", &main[..], &block(&[&sizes[..], &rest].concat()), packed, &block(&[0x7B, 0, 0x40, 7, 0])]
        .concat()
}

#[test]
fn a_text_model_that_no_console_holds_is_refused() {
    // The packed bytes name the size, one less, in MiB.
    let of = |megabytes: u8| rar4(&[&[0xA1, megabytes - 1][..], &[0; 12]].concat());
    assert_eq!((of(128).len(), failure(&of(128))), (74, Error::Unsupported("text model beyond 32 MiB")));
    assert_eq!(failure(&of(33)), Error::Unsupported("text model beyond 32 MiB"));
    // One that fits is built, and its byte is wrong.
    assert_eq!(failure(&of(32)), Error::BadCrc("file data"));
    let (root, fs, state) = card("rar-model", "pack.rar", &of(128));
    extract(&fs, &state, "/pack.rar", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).contains("unsupported compression"), "{}", last(&state));
    assert!(!root.join("pack/a").exists());
}

/// A RAR5 of a megabyte, its filters begun at `starts`.
fn filters5(starts: impl IntoIterator<Item = u32>) -> Vec<u8> {
    let mut lengths = [0u8; 306 + 64 + 16 + 44];
    (lengths[65], lengths[256], lengths[306]) = (1, 1, 1);
    let mut bits = Bits::default();
    put_lengths(&mut bits, &lengths);
    for start in starts {
        // The filter's code, its start, four bytes, its kind.
        [(1, 1), (3, 2), (start.swap_bytes(), 32), (4, 10), (1, 3)]
            .iter()
            .for_each(|(value, width)| bits.put(*value, *width));
    }
    rar5(&block(&bits), 1 << 20, 0)
}

/// The same as a RAR4.
fn filters4(count: usize) -> Vec<u8> {
    let mut lengths = [0u8; 299 + 60 + 17 + 28];
    (lengths[65], lengths[257]) = (1, 1);
    let mut bits = Bits::default();
    bits.put(0, 2);
    put_lengths(&mut bits, &lengths);
    // The first brings its length and a program, 26 bits.
    [(1, 1), (0x23, 8), (0, 6), (1, 6), (1, 6), (0, 14)].iter().for_each(|(value, width)| bits.put(*value, *width));
    // The others are like it: their code, flags and start.
    (1..count).for_each(|_| bits.put(1 << 16, 17));
    rar4(&bits.bytes)
}

#[test]
fn a_rar_leaves_only_so_many_filters_waiting() {
    let full = Error::Malformed("too many pending filters");
    let starts = |count| (0..count).map(|at| 4 * at);
    // As many as may wait fail later, without output.
    assert_eq!(failure(&filters5(starts(8192))), Error::Malformed("unpacked size mismatch"));
    assert_eq!(failure(&filters4(8192)), Error::Unsupported("RAR VM program filter"));
    for (test, bytes) in [("rar5-filters", filters5(starts(8193))), ("rar4-filters", filters4(8193))] {
        assert_eq!(failure(&bytes), full, "{test}");
        let (root, fs, state) = card(test, "pack.rar", &bytes);
        extract(&fs, &state, "/pack.rar", Unpack::default(), Reach::Anywhere);
        assert!(last(&state).contains("damaged archive"), "{}", last(&state));
        assert!(!root.join("pack/a").exists(), "{test}");
    }
}

#[test]
fn an_output_that_memory_cannot_hold_is_a_failure() {
    let bytes = rar5(&stream(0), 1 << 62, 0);
    assert_eq!(failure(&bytes), Error::Unsupported("no memory for the output"));
}

#[test]
fn a_rars_filters_work_on_each_byte_once() {
    let lacks_bytes = Error::Malformed("unpacked size mismatch");
    assert_eq!(failure(&filters5([0, 4])), lacks_bytes);
    assert_eq!(failure(&filters5([0, 3])), Error::Malformed("invalid filter parameters"));
    // Its last four bytes, then one past them.
    let last = (1 << 20) - 4;
    assert_eq!(failure(&filters5([last])), lacks_bytes);
    assert_eq!(failure(&filters5([last + 1])), Error::Malformed("invalid filter parameters"));
}

#[test]
fn a_rar_stops_soon_after_it_is_told_to() {
    let bytes = 1 + 16_001 * REPEAT_BYTES;
    for (test, bytes) in [("rar5", rar5(&stream(16_000), bytes, 0)), ("rar4", filters4(8192))] {
        let archive = Archive::open(&bytes).unwrap();
        for most in [0, 1, 30] {
            let asked = Cell::new(0);
            let is_stopped = || asked.replace(asked.get() + 1) == most;
            assert_eq!(archive.extract_unless(&archive.entries()[0], &is_stopped), Err(Error::Stopped), "{test}");
            assert_eq!(asked.get(), most + 1, "{test}");
        }
    }
}

#[test]
fn a_rar4_filter_ends_inside_its_member() {
    // The member is one byte; the filter varies.
    let of = |start: u32, length: u32| {
        let mut lengths = [0u8; 299 + 60 + 17 + 28];
        (lengths[65], lengths[257]) = (1, 1);
        let mut bits = Bits::default();
        bits.put(0, 2);
        put_lengths(&mut bits, &lengths);
        [(1, 1), (0x26, 8), (0, 8), (3, 2), (start, 32), (length, 6), (1, 6), (0, 10)]
            .iter()
            .for_each(|(value, width)| bits.put(*value, *width));
        failure(&rar4(&[bits.bytes, vec![0; 4]].concat()))
    };
    assert_eq!(of(0, 1), Error::Unsupported("RAR VM program filter"));
    // To 32 bits the last start is minus one.
    for (start, length) in [(0, 2), (1, 1), (u32::MAX, 1)] {
        assert_eq!(of(start, length), Error::Malformed("filter block past its member"), "{start} {length}");
    }
}
