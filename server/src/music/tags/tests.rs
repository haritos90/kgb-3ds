mod shown;

use std::io;

use super::*;

/// An ID3v2 tag of `version` holding `frames`, sized as written.
fn tag(version: u8, flags: u8, frames: &[(&[u8], Vec<u8>)]) -> Vec<u8> {
    let flagged: Vec<(&[u8], u16, Vec<u8>)> = frames.iter().map(|(id, data)| (*id, 0, data.clone())).collect();
    tag_flagged(version, flags, &flagged)
}

fn tag_flagged(version: u8, flags: u8, frames: &[(&[u8], u16, Vec<u8>)]) -> Vec<u8> {
    let mut body = Vec::new();
    for (id, frame_flags, data) in frames {
        body.extend(*id);
        let size = data.len() as u32;
        match version {
            2 => body.extend(&size.to_be_bytes()[1..]),
            3 => body.extend(size.to_be_bytes()),
            _ => body.extend(safe(size)),
        }
        if version > 2 {
            body.extend(frame_flags.to_be_bytes());
        }
        body.extend(data);
    }
    let mut out = vec![b'I', b'D', b'3', version, 0, flags];
    out.extend(safe(body.len() as u32));
    out.extend(body);
    out
}

fn safe(n: u32) -> [u8; 4] {
    [(n >> 21) as u8 & 0x7F, (n >> 14) as u8 & 0x7F, (n >> 7) as u8 & 0x7F, n as u8 & 0x7F]
}

fn latin(text: &str) -> Vec<u8> {
    let mut data = vec![0];
    data.extend(text.as_bytes());
    data
}

/// In-memory `FileRead` counting bytes and guarding skipped ranges.
struct GuardedMem {
    data: Vec<u8>,
    forbidden: Option<(u64, u64)>,
    bytes_read: usize,
}

impl GuardedMem {
    fn new(data: Vec<u8>, forbidden: Option<(u64, u64)>) -> GuardedMem {
        GuardedMem { data, forbidden, bytes_read: 0 }
    }
}

impl FileRead for GuardedMem {
    fn size(&self) -> u64 {
        self.data.len() as u64
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let start = usize::try_from(offset).unwrap_or(self.data.len()).min(self.data.len());
        let take = (self.data.len() - start).min(buffer.len());
        if let Some((forbid_start, forbid_end)) = self.forbidden {
            let end = offset + take as u64;
            assert!(
                end <= forbid_start || offset >= forbid_end,
                "read [{offset}..{end}) touched skipped payload [{forbid_start}..{forbid_end})"
            );
        }
        buffer[..take].copy_from_slice(&self.data[start..start + take]);
        self.bytes_read += take;
        Ok(take)
    }
}

#[test]
fn an_id3v2_3_tag_names_title_artist_album_and_track() {
    let mut utf16 = vec![1, 0xFF, 0xFE];
    utf16.extend("Salt and Static".encode_utf16().flat_map(u16::to_le_bytes));
    let bytes = tag(
        3,
        0,
        &[
            (b"TIT2", utf16),
            (b"TPE1", latin("Northbound Tide")),
            (b"TALB", latin("Coastal Drive\0")),
            (b"TRCK", latin("2/9")),
            (b"TPOS", latin("2/3")),
            (b"COMM", latin("not read")),
        ],
    );
    let tags = id3v2(&bytes);
    assert_eq!(tags.title, "Salt and Static");
    assert_eq!(tags.artist, "Northbound Tide");
    assert_eq!(tags.album, "Coastal Drive");
    assert_eq!(tags.track, Some(2));
    assert_eq!(tags.disc, Some(2));
    assert_eq!(id3v2_len(&bytes), bytes.len());
}

#[test]
fn versions_2_and_4_read_alike() {
    let mut utf8 = vec![3];
    utf8.extend("Gulls Över Grey Water\0Second".as_bytes());
    let four = id3v2(&tag(4, 0, &[(b"TIT2", utf8), (b"TRCK", latin("6")), (b"TPOS", latin("1/2"))]));
    assert_eq!((four.title.as_str(), four.track, four.disc), ("Gulls Över Grey Water, Second", Some(6), Some(1)));
    let mut big = vec![2];
    big.extend("Fog Signal".encode_utf16().flat_map(u16::to_be_bytes));
    let two = id3v2(&tag(2, 0, &[(b"TT2", big), (b"TP1", latin("Northbound Tide")), (b"TPA", latin("3/4"))]));
    assert_eq!((two.title.as_str(), two.artist.as_str(), two.disc), ("Fog Signal", "Northbound Tide", Some(3)));
}

#[test]
fn no_tag_reads_as_empty() {
    assert!(id3v2(b"").is_empty());
    assert!(id3v2(&[0xFF, 0xFB, 0x90, 0x64, 0, 0, 0, 0, 0, 0, 0]).is_empty());
    assert!(id3v1(&[0; 128]).is_empty());
    assert!(riff_info(b"").is_empty());
    assert_eq!(id3v2_len(b"ID"), 0);
}

#[test]
fn id3v2_len_rejects_invalid_headers() {
    // Version outside 2..=4 returns 0, not 10.
    assert_eq!(id3v2_len(b"ID3\x01\x00\x00\x00\x00\x00\x05"), 0);
    assert_eq!(id3v2_len(b"ID3\x05\x00\x00\x00\x00\x00\x05"), 0);
    assert_eq!(id3v2_len(b"ID3\xFF\x00\x00\x00\x00\x00\x05"), 0);
    // Revision 0xFF is invalid.
    assert_eq!(id3v2_len(b"ID3\x03\xFF\x00\x00\x00\x00\x05"), 0);
    // Non-syncsafe size byte (bit 7 set) returns 0, not 10.
    assert_eq!(id3v2_len(b"ID3\x03\x00\x00\x00\x00\x80\x05"), 0);
    assert_eq!(id3v2_len(b"ID3\x04\x00\x00\x00\x00\x00\xFF"), 0);
    // Only v2.4 adds a 10-byte footer on bit 4.
    assert_eq!(id3v2_len(b"ID3\x04\x00\x10\x00\x00\x00\x05"), 25);
    assert_eq!(id3v2_len(b"ID3\x03\x00\x10\x00\x00\x00\x05"), 15);
}

#[test]
fn a_malformed_tag_keeps_what_reads_and_never_fails() {
    let good = tag(3, 0, &[(b"TIT2", latin("Paper Lanterns")), (b"TPE1", latin("Northbound Tide"))]);
    // Cut inside the second frame: the first still reads.
    let cut = &good[..good.len() - 4];
    assert_eq!(id3v2(cut).title, "Paper Lanterns");
    assert_eq!(id3v2(cut).artist, "");
    // A frame longer than the tag ends the reading.
    let mut lying = tag(3, 0, &[(b"TIT2", latin("Midnight Ferry"))]);
    lying[14..18].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(id3v2(&lying).is_empty());
    // Padding, bad names, versions or UTF-16: no panic.
    let mut padded = tag(3, 0, &[(b"TIT2", latin("Last Bus Home"))]);
    padded.extend([0; 40]);
    assert_eq!(id3v2(&padded).title, "Last Bus Home");
    assert!(id3v2(&tag(3, 0, &[(b"ti!2", latin("x"))])).is_empty());
    assert!(id3v2(&tag(9, 0, &[(b"TIT2", latin("x"))])).is_empty());
    assert_eq!(id3v2(&tag(3, 0, &[(b"TIT2", vec![1, 0xFF, 0xFE, 0x41])])).title, "");
    assert_eq!(id3v2(&tag(3, 0, &[(b"TIT2", vec![1, 0xFF, 0xFE, 0x00, 0xD8])])).title, "\u{FFFD}");
    assert_eq!(id3v2(&tag(3, 0, &[(b"TRCK", latin("side B"))])).track, None);
    assert_eq!(id3v2(&tag(3, 0, &[(b"TPOS", latin("0/2"))])).disc, None);
    assert!(id3v2(&tag(3, 0x40, &[(b"TIT2", latin("x"))])).is_empty());
}

#[test]
fn streaming_id3v2_skips_100k_apic_without_reading_payload() {
    let apic = vec![0xAB; 100 * 1024];
    let bytes = tag(
        3,
        0,
        &[
            (b"APIC", apic),
            (b"TIT2", latin("After Cover Art")),
            (b"TPE2", latin("Album Band")),
            (b"TPE1", latin("Track Artist")),
            (b"TALB", latin("Big Art Album")),
            (b"TRCK", latin("7/12")),
            (b"TPOS", latin("2/2")),
        ],
    );
    // APIC payload spans [20 .. 20 + 100 KiB).
    let mut file = GuardedMem::new(bytes.clone(), Some((20, 20 + 100 * 1024)));
    let tags = id3v2_from(&mut file, 0, bytes.len() as u64);
    assert_eq!(tags.title, "After Cover Art");
    assert_eq!(tags.artist, "Track Artist");
    assert_eq!(tags.album_artist, "Album Band");
    assert_eq!(tags.album, "Big Art Album");
    assert_eq!(tags.track, Some(7));
    assert_eq!(tags.disc, Some(2));
    assert!(file.bytes_read < 512, "read {} bytes despite skipping 100 KiB APIC", file.bytes_read);

    // Without TPE1, TPE2 and v2.2 TP2 populate both fields.
    let fallback_v3 = id3v2(&tag(3, 0, &[(b"TPE2", latin("Ensemble Only"))]));
    assert_eq!((fallback_v3.artist.as_str(), fallback_v3.album_artist.as_str()), ("Ensemble Only", "Ensemble Only"));
    let fallback_v2 = id3v2(&tag(2, 0, &[(b"TP2", latin("V2 Ensemble"))]));
    assert_eq!((fallback_v2.artist.as_str(), fallback_v2.album_artist.as_str()), ("V2 Ensemble", "V2 Ensemble"));

    // Late TPE2 after all other frames is still read.
    let late_tpe2 = id3v2(&tag(
        3,
        0,
        &[
            (b"TIT2", latin("Song")),
            (b"TPE1", latin("Main feat. Guest")),
            (b"TALB", latin("Record")),
            (b"TRCK", latin("1")),
            (b"TPOS", latin("1")),
            (b"TPE2", latin("Main")),
        ],
    ));
    assert_eq!((late_tpe2.artist.as_str(), late_tpe2.album_artist.as_str()), ("Main feat. Guest", "Main"));
}

#[test]
fn empty_or_hidden_frames_never_clobber_populated_fields() {
    let bytes = tag_flagged(
        3,
        0,
        &[
            (b"TIT2", 0x0080, latin("compressed first")),
            (b"TIT2", 0, latin("First Valid Title")),
            (b"TIT2", 0, latin("")),
            (b"TIT2", 0, latin("   ")),
            (b"TIT2", 0x0080, latin("compressed later")),
            (b"TIT2", 0, latin("Second Valid Title")),
            (b"TRCK", 0, latin("bonus")),
            (b"TRCK", 0, latin("4/10")),
            (b"TRCK", 0, latin("9/10")),
        ],
    );
    let tags = id3v2(&bytes);
    assert_eq!(tags.title, "First Valid Title");
    assert_eq!(tags.track, Some(4));

    // Unknown encoding bytes return empty without clobbering valid text.
    let unknown_enc = tag(3, 0, &[(b"TIT2", vec![4, b'B', b'a', b'd']), (b"TIT2", latin("Good"))]);
    assert_eq!(id3v2(&unknown_enc).title, "Good");
    assert_eq!(id3v2(&tag(3, 0, &[(b"TIT2", vec![0xFF, b'X'])])).title, "");
}

#[test]
fn valid_v23_and_v24_extended_headers_precede_frames() {
    let frame = [b"TIT2".as_slice(), &14u32.to_be_bytes(), &[0, 0], &latin("After V23 Ext")].concat();
    let mut body_v3 = vec![0, 0, 0, 6, 0, 0, 0, 0, 0, 0];
    body_v3.extend(&frame);
    let mut raw_v3 = vec![b'I', b'D', b'3', 3, 0, 0x40];
    raw_v3.extend(safe(body_v3.len() as u32));
    raw_v3.extend(body_v3);
    assert_eq!(id3v2(&raw_v3).title, "After V23 Ext");

    let frame_v4 = [b"TIT2".as_slice(), &safe(14), &[0, 0], &latin("After V24 Ext")].concat();
    let mut body_v4 = vec![0, 0, 0, 6, 1, 0];
    body_v4.extend(&frame_v4);
    let mut raw_v4 = vec![b'I', b'D', b'3', 4, 0, 0x40];
    raw_v4.extend(safe(body_v4.len() as u32));
    raw_v4.extend(body_v4);
    assert_eq!(id3v2(&raw_v4).title, "After V24 Ext");

    // Reject v2.4 extended header shorter than 6 bytes.
    let mut bad_v4 = vec![b'I', b'D', b'3', 4, 0, 0x40, 0, 0, 0, 6, 0, 0, 0, 5, 0, 0];
    bad_v4.extend(&frame_v4);
    assert!(id3v2(&bad_v4).is_empty());

    // Reject extended header when fewer than 4 body bytes remain.
    assert!(id3v2(b"ID3\x04\x00\x40\x00\x00\x00\x02\x00\x00").is_empty());
}

#[test]
fn unsynchronised_and_hidden_frames_are_handled() {
    let mut data = vec![0, 0xFF, 0x00];
    data.extend(b"Tide");
    // The frame's size counts the bytes once resynchronised.
    let mut bytes = tag(3, 0x80, &[(b"TIT2", data)]);
    bytes[17] = 6;
    let title = id3v2(&bytes).title;
    assert_eq!(title, "ÿTide");
    let mut compressed = tag(3, 0, &[(b"TIT2", latin("hidden")), (b"TALB", latin("Coastal Drive"))]);
    compressed[19] = 0x80;
    let tags = id3v2(&compressed);
    assert_eq!((tags.title.as_str(), tags.album.as_str()), ("", "Coastal Drive"));
}

#[test]
fn id3v2_4_grouping_global_unsync_and_dli_resync_order() {
    // v2.3 grouping identity (0x0020) strips 1 byte.
    let mut grouped_v3 = vec![0x42];
    grouped_v3.extend(latin("Grouped V3"));
    let v3 = id3v2(&tag_flagged(3, 0, &[(b"TIT2", 0x0020, grouped_v3)]));
    assert_eq!(v3.title, "Grouped V3");

    // v2.4 grouping identity (0x0040) strips 1 byte.
    let mut grouped_v4 = vec![0x42];
    grouped_v4.extend(latin("Grouped V4"));
    let v4 = id3v2(&tag_flagged(4, 0, &[(b"TIT2", 0x0040, grouped_v4)]));
    assert_eq!(v4.title, "Grouped V4");

    // v2.4 global unsync still skips APIC and resyncs text.
    let mut unsync_text = vec![0, 0xFF, 0x00];
    unsync_text.extend(b"Signal");
    let global_v4 = tag_flagged(4, 0x80, &[(b"APIC", 0, vec![0x55; 32 * 1024]), (b"TIT2", 0, unsync_text)]);
    let mut file = GuardedMem::new(global_v4.clone(), Some((20, 20 + 32 * 1024)));
    let tags = id3v2_from(&mut file, 0, global_v4.len() as u64);
    assert_eq!(tags.title, "ÿSignal");

    // Resync must run before stripping v2.4 grouping and DLI bytes.
    let mut dli_unsync = vec![0xFF, 0x00, 0x00, 0x00, 0x00, 0x06, 0x03];
    dli_unsync.extend("Wäve".as_bytes());
    let tags = id3v2(&tag_flagged(4, 0, &[(b"TIT2", 0x0043, dli_unsync)]));
    assert_eq!(tags.title, "Wäve");

    // Global and per-frame unsync flags must resync only once.
    let both = tag_flagged(4, 0x80, &[(b"TIT2", 0x0002, vec![0, 0xFF, 0x00, 0x00, b'A'])]);
    assert_eq!(id3v2(&both).title, "ÿ, A");
}

#[test]
fn itunes_non_syncsafe_v24_frame_sizes_are_handled() {
    // Bit 7 set in frame size: big-endian 200.
    let mut body = Vec::new();
    body.extend(b"APIC");
    body.extend(200u32.to_be_bytes());
    body.extend([0, 0]);
    body.extend(vec![0xCC; 200]);
    body.extend(b"TIT2");
    body.extend(safe(11));
    body.extend([0, 0]);
    body.extend(latin("After Bit7"));
    let mut raw = vec![b'I', b'D', b'3', 4, 0, 0];
    raw.extend(safe(body.len() as u32));
    raw.extend(body);
    assert_eq!(id3v2(&raw).title, "After Bit7");

    // Big-endian 300 with all bytes under 0x80.
    for fill in [0xDDu8, 0x00u8] {
        let mut body = Vec::new();
        body.extend(b"APIC");
        body.extend(300u32.to_be_bytes());
        body.extend([0, 0]);
        body.extend(vec![fill; 300]);
        body.extend(b"TIT2");
        body.extend(safe(10));
        body.extend([0, 0]);
        body.extend(latin("After BE!"));
        let mut raw = vec![b'I', b'D', b'3', 4, 0, 0];
        raw.extend(safe(body.len() as u32));
        raw.extend(body);
        let mut file = GuardedMem::new(raw.clone(), None);
        assert_eq!(id3v2_from(&mut file, 0, raw.len() as u64).title, "After BE!");
    }

    // Case 3: Spec-compliant syncsafe 300 (0x0000022C) still uses syncsafe.
    let compliant = tag(4, 0, &[(b"APIC", vec![0xEE; 300]), (b"TIT2", latin("Syncsafe OK"))]);
    assert_eq!(id3v2(&compliant).title, "Syncsafe OK");
}

#[test]
fn windows_1252_chars_preserved_in_latin1_and_id3v1() {
    // Smart quotes, dashes, euro, ellipsis and trademark bytes.
    let sample = [0x93, b'H', b'i', 0x92, b's', 0x94, b' ', 0x96, b' ', 0x97, b' ', 0x80, 0x85, 0x99];
    let mut payload = vec![0];
    payload.extend(sample);
    let tags = id3v2(&tag(3, 0, &[(b"TIT2", payload)]));
    assert_eq!(tags.title, "“Hi’s” – — €…™");

    let mut v1 = [0u8; 128];
    v1[..3].copy_from_slice(b"TAG");
    v1[3..3 + sample.len()].copy_from_slice(&sample);
    assert_eq!(id3v1(&v1).title, "“Hi’s” – — €…™");
}

#[test]
fn id3v2_4_multi_value_frames_join_with_comma_space() {
    let mut utf8 = vec![3];
    utf8.extend("Artist One\0\0Artist Two\0  \0Artist Three\0".as_bytes());
    let v4 = id3v2(&tag(4, 0, &[(b"TPE1", utf8)]));
    assert_eq!(v4.artist, "Artist One, Artist Two, Artist Three");

    // UTF-16 with BOM before each value.
    let mut utf16 = vec![1, 0xFF, 0xFE];
    utf16.extend("One".encode_utf16().flat_map(u16::to_le_bytes));
    utf16.extend([0, 0, 0xFF, 0xFE]);
    utf16.extend("Two".encode_utf16().flat_map(u16::to_le_bytes));
    let v4_u16 = id3v2(&tag(4, 0, &[(b"TPE1", utf16)]));
    assert_eq!(v4_u16.artist, "One, Two");

    // v2.3 keeps only text before the first NUL.
    let v3 = id3v2(&tag(3, 0, &[(b"TIT2", latin("Only First\0Junk"))]));
    assert_eq!(v3.title, "Only First");
}

#[test]
fn oversized_text_frame_is_bounded_and_continues() {
    let mut big_title = vec![0];
    big_title.extend(std::iter::repeat_n(b'A', 10 * 1024));
    let bytes = tag(3, 0, &[(b"TIT2", big_title), (b"TPE1", latin("Still Read"))]);
    let mut file = GuardedMem::new(bytes.clone(), None);
    let tags = id3v2_from(&mut file, 0, bytes.len() as u64);
    assert_eq!(tags.title.len(), TEXT_MAX_CHARS);
    assert_eq!(tags.artist, "Still Read");
    assert!(file.bytes_read < 4500, "read {} bytes for 10 KiB TIT2", file.bytes_read);
}

#[test]
fn id3v1_and_riff_info_read() {
    let mut last = [0u8; 128];
    last[..3].copy_from_slice(b"TAG");
    last[3..17].copy_from_slice(b"Harbour Lights");
    last[63..76].copy_from_slice(b"Coastal Drive");
    last[126] = 1;
    let tags = id3v1(&last);
    assert_eq!((tags.title.as_str(), tags.album.as_str(), tags.track), ("Harbour Lights", "Coastal Drive", Some(1)));
    last[125] = b'x';
    assert_eq!(id3v1(&last).track, None);
    let mut info = b"INFOINAM".to_vec();
    info.extend(5u32.to_le_bytes());
    info.extend(b"Tide\0\0IART");
    info.extend(900u32.to_le_bytes());
    let tags = riff_info(&info);
    assert_eq!((tags.title.as_str(), tags.artist.as_str()), ("Tide", ""));
}

#[test]
fn riff_info_keeps_valid_utf8_and_falls_back_to_windows_1252() {
    let chunk = |id: &[u8; 4], bytes: &[u8]| -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend((bytes.len() as u32).to_le_bytes());
        out.extend(bytes);
        if bytes.len() % 2 == 1 {
            out.push(0);
        }
        out
    };
    let mut info = b"INFO".to_vec();
    // Invalid UTF-8 bytes with accented e, smart quotes and euro.
    let win1252_title = [b'C', b'a', b'f', 0xE9, b' ', 0x93, b'H', b'i', 0x92, b's', 0x94, b' ', 0x80, 0];
    let win1252_artist = [b'R', b'e', b'n', 0xE9, b' ', 0x96, b' ', 0x97, 0x85, 0x99, 0];
    let utf8_album = "Über Café\0".as_bytes();
    info.extend(chunk(b"INAM", &win1252_title));
    info.extend(chunk(b"IART", &win1252_artist));
    info.extend(chunk(b"IPRD", utf8_album));
    let tags = riff_info(&info);
    assert_eq!(tags.title, "Café “Hi’s” €");
    assert_eq!(tags.artist, "René – —…™");
    assert_eq!(tags.album, "Über Café");
}

#[test]
fn tags_fill_each_other() {
    let first = Tags { title: "Fog Signal".into(), ..Tags::default() };
    let second = Tags {
        title: "x".into(),
        album_artist: "Sea Band".into(),
        album: "Coastal Drive".into(),
        track: Some(8),
        disc: Some(2),
        ..Tags::default()
    };
    let both = first.or(second);
    assert_eq!(
        (both.title.as_str(), both.album_artist.as_str(), both.album.as_str(), both.track, both.disc),
        ("Fog Signal", "Sea Band", "Coastal Drive", Some(8), Some(2))
    );
    assert!(!Tags { disc: Some(1), ..Tags::default() }.is_empty());
    assert!(!Tags { album_artist: "Sea Band".into(), ..Tags::default() }.is_empty());
}
