//! The version text a FIRM's build carries in its sections.

use std::io;
use std::ops::Range;

use crate::bytes::u32_le;
use crate::card::read_exact_at;
use crate::platform::FileRead;

const MAGIC: &[u8] = b"FIRM";
/// The magic, the entry points and the section headers.
const HEADER_BYTES: usize = 0x100;
const SECTIONS_AT: usize = 0x40;
const SECTION_BYTES: usize = 0x30;
const SECTION_COUNT: usize = 4;
const SECTION_SIZE_AT: usize = 8;
/// Bytes read at a time.
pub const CHUNK_BYTES: usize = 32 * 1024;
/// The longest version text kept, such as `v2.2.3-12-gabcdef12`.
const VERSION_MAX_BYTES: usize = 40;
const PARTS: usize = 3;
/// Marks `git describe` appends to a version.
const SUFFIX_STARTS: [u8; 3] = *b"-+_";

/// What a chunked search looks for.
pub struct Needle<'a, T> {
    /// Bytes kept across reads: the longest text found.
    pub keep: usize,
    /// The first text that starts before the given position.
    pub find: &'a dyn Fn(&[u8], usize) -> Option<T>,
}

/// The first marker's version, with the marker's place in `markers`.
pub fn marked_version(
    file: &mut dyn FileRead,
    buffer: &mut [u8],
    markers: &[&str],
) -> io::Result<Option<(usize, String)>> {
    let size = file.size();
    let longest = markers.iter().map(|marker| marker.len()).max().unwrap_or_default();
    let keep = longest + VERSION_MAX_BYTES;
    if markers.iter().any(|marker| marker.is_empty()) || longest == 0 || buffer.len() <= keep {
        return Ok(None);
    }
    let firsts: Vec<u8> = markers.iter().filter_map(|marker| marker.bytes().next()).collect();
    let find = |bytes: &[u8], starts: usize| find_marked(bytes, starts, markers, &firsts);
    let needle = Needle { keep, find: &find };
    let mut header = [0u8; HEADER_BYTES];
    if size >= HEADER_BYTES as u64 {
        read_exact_at(file, 0, &mut header)?;
    }
    let is_firm = size >= HEADER_BYTES as u64 && header.starts_with(MAGIC);
    let whole = (!is_firm).then_some(0..size);
    for range in whole.into_iter().chain(sections(&header, size).filter(|_| is_firm)) {
        if let Some(found) = search(file, range, buffer, &needle)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// Each section's bytes within the file, in the header's order.
fn sections(header: &[u8], size: u64) -> impl Iterator<Item = Range<u64>> + '_ {
    (0..SECTION_COUNT).filter_map(move |i| {
        let at = SECTIONS_AT + i * SECTION_BYTES;
        let start = u64::from(u32_le(header, at)?);
        let end = start.saturating_add(u64::from(u32_le(header, at + SECTION_SIZE_AT)?)).min(size);
        (start < end).then_some(start..end)
    })
}

/// The first text `needle` finds within `range`.
pub fn search<T>(
    file: &mut dyn FileRead,
    range: Range<u64>,
    buffer: &mut [u8],
    needle: &Needle<T>,
) -> io::Result<Option<T>> {
    let (mut at, mut kept) = (range.start, 0);
    while at < range.end {
        let wanted = (buffer.len() - kept).min(usize::try_from(range.end - at).unwrap_or(usize::MAX));
        read_exact_at(file, at, &mut buffer[kept..kept + wanted])?;
        at += wanted as u64;
        let filled = kept + wanted;
        // A marker near the end waits for its version.
        let starts = if at < range.end { filled - needle.keep } else { filled };
        if let Some(found) = (needle.find)(&buffer[..filled], starts) {
            return Ok(Some(found));
        }
        buffer.copy_within(starts..filled, 0);
        kept = filled - starts;
    }
    Ok(None)
}

/// A version after a marker that starts before `starts`.
fn find_marked(bytes: &[u8], starts: usize, markers: &[&str], firsts: &[u8]) -> Option<(usize, String)> {
    let mut at = 0;
    while at < starts {
        at += bytes[at..starts].iter().position(|byte| firsts.contains(byte))?;
        let rest = &bytes[at..];
        let mut matching = markers.iter().enumerate().filter(|(_, marker)| rest.starts_with(marker.as_bytes()));
        if let Some(found) = matching.find_map(|(i, marker)| version_after(rest, marker.len()).map(|value| (i, value)))
        {
            return Some(found);
        }
        at += 1;
    }
    None
}

/// The version after the `length`-byte marker at `bytes`.
fn version_after(bytes: &[u8], length: usize) -> Option<String> {
    let text = &bytes[length - 1..];
    if !text.get(1)?.is_ascii_digit() {
        return None;
    }
    let shown = text.iter().take(VERSION_MAX_BYTES).take_while(|byte| is_version_byte(**byte)).count();
    let text = &text[..shown];
    let core = dotted_length(&text[1..])? + 1;
    let keeps_suffix = text.get(core).is_some_and(|byte| SUFFIX_STARTS.contains(byte));
    Some(String::from_utf8_lossy(&text[..if keeps_suffix { text.len() } else { core }]).into_owned())
}

/// Bytes of the leading `1.2.3`; none without three numbers.
fn dotted_length(bytes: &[u8]) -> Option<usize> {
    let mut at = 0;
    for part in 0..PARTS {
        let digits = bytes[at..].iter().take_while(|byte| byte.is_ascii_digit()).count();
        if digits == 0 {
            return None;
        }
        at += digits;
        if part + 1 < PARTS {
            (bytes.get(at) == Some(&b'.')).then_some(())?;
            at += 1;
        }
    }
    Some(at)
}

/// Letters, digits and the marks `git describe` writes.
fn is_version_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+')
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    const MARKER: &str = "GodMode9 v";
    const KEEP_BYTES: usize = MARKER.len() + VERSION_MAX_BYTES;

    /// Reads from memory, counting the bytes asked for.
    struct Memory<'a> {
        bytes: &'a [u8],
        read: u64,
    }

    impl FileRead for Memory<'_> {
        fn size(&self) -> u64 {
            self.bytes.len() as u64
        }

        fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
            let rest = self.bytes.get(offset as usize..).unwrap_or_default();
            let n = rest.len().min(buffer.len());
            buffer[..n].copy_from_slice(&rest[..n]);
            self.read += n as u64;
            Ok(n)
        }
    }

    /// A FIRM whose sections hold `sections`, one after another.
    pub fn firm(sections: &[&[u8]]) -> Vec<u8> {
        let mut bytes = vec![0u8; 0x200];
        bytes[..4].copy_from_slice(MAGIC);
        for (i, section) in sections.iter().enumerate() {
            let (at, offset) = (SECTIONS_AT + i * SECTION_BYTES, bytes.len() as u32);
            bytes[at..at + 4].copy_from_slice(&offset.to_le_bytes());
            bytes[at + SECTION_SIZE_AT..at + SECTION_SIZE_AT + 4]
                .copy_from_slice(&(section.len() as u32).to_le_bytes());
            bytes.extend_from_slice(section);
        }
        bytes
    }

    /// `text` at `at` in `size` bytes of filler.
    fn placed(size: usize, at: usize, text: &[u8]) -> Vec<u8> {
        let mut bytes: Vec<u8> = (0..size).map(|i| (i % 251) as u8 | 0x80).collect();
        bytes[at..at + text.len()].copy_from_slice(text);
        bytes
    }

    fn version_in(bytes: &[u8], chunk: usize) -> (Option<String>, u64) {
        let mut file = Memory { bytes, read: 0 };
        let found = marked_version(&mut file, &mut vec![0u8; chunk], &[MARKER]).unwrap();
        (found.map(|(_, version)| version), file.read)
    }

    #[test]
    fn a_release_build_gives_its_tag() {
        let code = placed(5000, 100, b"GodMode9 v.1.4.1 and below");
        let data = placed(9000, 4000, b"GodMode9 v2.2.3\0");
        let (found, read) = version_in(&firm(&[&code, &data, b"arm11"]), 1024);
        assert_eq!(found.as_deref(), Some("v2.2.3"));
        assert!(read < 0x100 + 5000 + 9000, "{read}");
    }

    #[test]
    fn a_test_build_keeps_its_commit() {
        let data = placed(3000, 10, b"GodMode9 v2.2.3-12-gabcdef12\nnext");
        assert_eq!(version_in(&firm(&[&data]), 1024).0.as_deref(), Some("v2.2.3-12-gabcdef12"));
        let long = placed(3000, 10, &[b"GodMode9 v1.2.3-".as_slice(), &[b'x'; 80]].concat());
        assert_eq!(version_in(&firm(&[&long]), 1024).0.map(|text| text.len()), Some(VERSION_MAX_BYTES));
    }

    #[test]
    fn a_marker_across_reads_is_found() {
        for at in [1024 - 60, 1024 - 12, 1024 - 5, 1024 - 1, 1024, 2 * 1024 - KEEP_BYTES] {
            let data = placed(4096, at, b"GodMode9 v2.1.1\0");
            assert_eq!(version_in(&firm(&[&data]), 1024).0.as_deref(), Some("v2.1.1"), "{at}");
        }
        let end = placed(600, 600 - 15, b"GodMode9 v2.0.0");
        assert_eq!(version_in(&firm(&[&end]), 1024).0.as_deref(), Some("v2.0.0"));
    }

    #[test]
    fn one_pass_reads_every_marker() {
        let data = placed(4096, 3000, b"Other v1.2.3\0");
        let bytes = firm(&[&data]);
        let mut file = Memory { bytes: &bytes, read: 0 };
        let found = marked_version(&mut file, &mut vec![0u8; 1024], &[MARKER, "Other v"]).unwrap();
        assert_eq!(found, Some((1, "v1.2.3".to_string())));
        assert!(file.read < 2 * bytes.len() as u64, "{}", file.read);
        let mut none = Memory { bytes: &bytes, read: 0 };
        assert_eq!(marked_version(&mut none, &mut vec![0u8; 1024], &[MARKER, "Third v"]).unwrap(), None);
        assert!(none.read < 2 * bytes.len() as u64, "{}", none.read);
    }

    #[test]
    fn other_files_have_no_version() {
        let plain = placed(4096, 50, b"sdmc:/3ds/open_agb_firm\0");
        assert_eq!(version_in(&firm(&[&plain, &plain]), 1024).0, None);
        let mut unsigned = firm(&[&placed(512, 0, b"GodMode9 v2.2.3")]);
        unsigned[..4].copy_from_slice(b"NOPE");
        assert_eq!(version_in(&unsigned, 1024).0.as_deref(), Some("v2.2.3"));
        assert_eq!(version_in(b"FIRM", 1024), (None, 4));
        let outside = placed(4096, 4000, b"GodMode9 v2.2.3");
        let mut cut = firm(&[&outside]);
        cut[SECTIONS_AT + SECTION_SIZE_AT..SECTIONS_AT + SECTION_SIZE_AT + 4].copy_from_slice(&3000u32.to_le_bytes());
        assert_eq!(version_in(&cut, 1024).0, None);
        assert_eq!(version_in(&firm(&[&outside]), KEEP_BYTES).0, None);
    }
}
