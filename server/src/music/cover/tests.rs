mod fallback;
mod streaming;

use std::io;
use std::path::PathBuf;

use super::*;
use crate::host::HostFs;
use crate::platform::{FileRead, Fs};

pub(super) struct MemFile {
    pub(super) data: Vec<u8>,
}

impl FileRead for MemFile {
    fn size(&self) -> u64 {
        self.data.len() as u64
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let start = usize::try_from(offset).unwrap_or(self.data.len()).min(self.data.len());
        let take = buf.len().min(self.data.len() - start);
        buf[..take].copy_from_slice(&self.data[start..start + take]);
        Ok(take)
    }
}

pub(super) fn temp_fs(name: &str) -> (PathBuf, HostFs) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/cover-unit").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    (dir.clone(), HostFs::new(&dir).unwrap())
}

pub(super) fn write_file(fs: &dyn Fs, path: &str, bytes: &[u8]) {
    let parent = paths::parent(path);
    if parent != "/" {
        card::ensure_dirs(fs, parent).unwrap();
    }
    let mut handle = fs.create(path, Some(bytes.len() as u64)).unwrap();
    handle.write(bytes).unwrap();
    handle.finish().unwrap();
}

pub(super) fn fake_jpeg(tag: u8) -> Vec<u8> {
    vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 16, b'J', b'F', b'I', b'F', 0, 1, 1, 0, tag, 0xFF, 0xD9]
}

pub(super) fn fake_png(tag: u8) -> Vec<u8> {
    vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, tag, 0, 0, 0]
}

fn encode_syncsafe(value: u32) -> [u8; 4] {
    [((value >> 21) & 0x7F) as u8, ((value >> 14) & 0x7F) as u8, ((value >> 7) & 0x7F) as u8, (value & 0x7F) as u8]
}

pub(super) fn id3_tag(version: u8, flags: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![b'I', b'D', b'3', version, 0, flags];
    out.extend(encode_syncsafe(body.len() as u32));
    out.extend_from_slice(body);
    out
}

pub(super) fn id3_frame(version: u8, id: &[u8], flags: u16, payload: &[u8], syncsafe_size: bool) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(id);
    match version {
        2 => {
            let len = payload.len() as u32;
            out.extend([(len >> 16) as u8, (len >> 8) as u8, len as u8]);
        }
        3 => {
            out.extend((payload.len() as u32).to_be_bytes());
            out.extend(flags.to_be_bytes());
        }
        _ => {
            let size = if syncsafe_size {
                encode_syncsafe(payload.len() as u32)
            } else {
                (payload.len() as u32).to_be_bytes()
            };
            out.extend(size);
            out.extend(flags.to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
    out
}

pub(super) fn apic_payload(encoding: u8, mime: &[u8], pic_type: u8, desc: &[u8], image: &[u8]) -> Vec<u8> {
    let mut out = vec![encoding];
    out.extend_from_slice(mime);
    out.push(0);
    out.push(pic_type);
    out.extend_from_slice(desc);
    if encoding == 1 || encoding == 2 {
        out.extend([0, 0]);
    } else {
        out.push(0);
    }
    out.extend_from_slice(image);
    out
}

fn pic_v22_payload(encoding: u8, format: [u8; 3], pic_type: u8, desc: &[u8], image: &[u8]) -> Vec<u8> {
    let mut out = vec![encoding];
    out.extend_from_slice(&format);
    out.push(pic_type);
    out.extend_from_slice(desc);
    out.push(0);
    out.extend_from_slice(image);
    out
}

pub(super) fn flac_picture_body(pic_type: u32, mime: &[u8], desc: &[u8], image: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend(pic_type.to_be_bytes());
    body.extend((mime.len() as u32).to_be_bytes());
    body.extend_from_slice(mime);
    body.extend((desc.len() as u32).to_be_bytes());
    body.extend_from_slice(desc);
    body.extend([0u8; 16]);
    body.extend((image.len() as u32).to_be_bytes());
    body.extend_from_slice(image);
    body
}

fn flac_file(blocks: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut out = b"fLaC".to_vec();
    for (idx, (kind, body)) in blocks.iter().enumerate() {
        let is_last = idx + 1 == blocks.len();
        let len = body.len() as u32;
        out.push((if is_last { 0x80 } else { 0 }) | (*kind & 0x7F));
        out.extend([(len >> 16) as u8, (len >> 8) as u8, len as u8]);
        out.extend_from_slice(body);
    }
    out
}

pub(super) fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
        let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn ogg_page(flags: u8, serial: u32, packet: &[u8]) -> Vec<u8> {
    let mut lacing = Vec::new();
    let mut left = packet.len();
    while left >= 255 {
        lacing.push(255u8);
        left -= 255;
    }
    lacing.push(left as u8);
    let mut out = vec![0u8; 27];
    out[..4].copy_from_slice(b"OggS");
    out[5] = flags;
    out[14..18].copy_from_slice(&serial.to_le_bytes());
    out[26] = lacing.len() as u8;
    out.extend_from_slice(&lacing);
    out.extend_from_slice(packet);
    out
}

#[test]
fn extracts_id3v23_apic_prefers_front_cover_and_skips_url() {
    let other_img = fake_png(1);
    let front_img = fake_jpeg(2);
    let url_frame = id3_frame(3, b"APIC", 0, &apic_payload(0, b"-->", 3, b"link", b"https://example.com/a.jpg"), false);
    let title_frame = id3_frame(3, b"TIT2", 0, b"\x00Hello", false);
    let other_frame = id3_frame(3, b"APIC", 0, &apic_payload(0, b"image/png", 0, b"back", &other_img), false);
    let utf16_desc = [0xFF, 0xFE, b'c', 0, b'o', 0];
    let front_frame = id3_frame(3, b"APIC", 0, &apic_payload(1, b"image/jpeg", 3, &utf16_desc, &front_img), false);
    let body = [url_frame, title_frame, other_frame.clone(), front_frame].concat();
    let mut file = MemFile { data: id3_tag(3, 0, &body) };
    assert_eq!(extract_embedded(&mut file, Codec::Mp3), Some(front_img));

    // Without front cover, uses first valid picture.
    let mut fallback = MemFile { data: id3_tag(3, 0, &other_frame) };
    assert_eq!(extract_embedded(&mut fallback, Codec::Mp3), Some(other_img));
}

#[test]
fn extracts_id3v24_apic_with_syncsafe_be_fallback_and_unsync() {
    let mut big_jpg = fake_jpeg(9);
    big_jpg.resize(300, 0xAA);
    let apic_sync = id3_frame(4, b"APIC", 0, &apic_payload(3, b"image/jpeg", 3, b"cover", &big_jpg), true);
    let tit2 = id3_frame(4, b"TIT2", 0, b"\x03Song", true);
    let mut sync_file = MemFile { data: id3_tag(4, 0, &[apic_sync, tit2.clone()].concat()) };
    assert_eq!(extract_embedded(&mut sync_file, Codec::Mp3), Some(big_jpg.clone()));

    // Non-compliant v2.4 BE frame size (300 > 127) disambiguated cleanly.
    let apic_be = id3_frame(4, b"APIC", 0, &apic_payload(3, b"image/jpeg", 3, b"cover", &big_jpg), false);
    let mut be_file = MemFile { data: id3_tag(4, 0, &[apic_be, tit2].concat()) };
    assert_eq!(extract_embedded(&mut be_file, Codec::Mp3), Some(big_jpg));

    // Unsynchronised v2.4 frame with data-length indicator.
    let raw_img = fake_jpeg(7);
    let plain = apic_payload(3, b"image/jpeg", 3, b"", &raw_img);
    let mut framed = (plain.len() as u32).to_be_bytes().to_vec();
    framed.extend_from_slice(&plain);
    let mut unsynced = Vec::new();
    for byte in framed {
        unsynced.push(byte);
        if byte == 0xFF {
            unsynced.push(0x00);
        }
    }
    let frame = id3_frame(4, b"APIC", 0x0003, &unsynced, true);
    let mut unsync_file = MemFile { data: id3_tag(4, 0, &frame) };
    assert_eq!(extract_embedded(&mut unsync_file, Codec::Mp3), Some(raw_img));
}

#[test]
fn extracts_id3v22_pic_frame() {
    let img = fake_jpeg(4);
    let pic = id3_frame(2, b"PIC", 0, &pic_v22_payload(0, *b"JPG", 3, b"front", &img), false);
    let mut file = MemFile { data: id3_tag(2, 0, &pic) };
    assert_eq!(extract_embedded(&mut file, Codec::Mp3), Some(img));
}

#[test]
fn extracts_flac_picture_prefers_front_cover_and_skips_url() {
    let back = fake_png(3);
    let front = fake_jpeg(5);
    let streaminfo = vec![0u8; 34];
    let flac = flac_file(&[
        (0, streaminfo),
        (6, flac_picture_body(3, b"-->", b"url", b"https://example.com")),
        (6, flac_picture_body(4, b"image/png", b"back", &back)),
        (6, flac_picture_body(3, b"image/jpeg", b"front", &front)),
    ]);
    let mut file = MemFile { data: flac };
    assert_eq!(extract_embedded(&mut file, Codec::Flac), Some(front));
}

#[test]
fn extracts_ogg_vorbis_metadata_block_picture() {
    let img = fake_png(8);
    let encoded = encode_base64(&flac_picture_body(3, b"image/png", b"cover", &img));
    let comment_entry = format!("METADATA_BLOCK_PICTURE={encoded}");
    let mut comment = b"\x03vorbis".to_vec();
    comment.extend(3u32.to_le_bytes());
    comment.extend_from_slice(b"kgb");
    comment.extend(1u32.to_le_bytes());
    comment.extend((comment_entry.len() as u32).to_le_bytes());
    comment.extend_from_slice(comment_entry.as_bytes());
    comment.push(1);
    let mut ogg = ogg_page(0x02, 7, b"\x01vorbis\0\0\0\0\x02\x44\xac\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x88\x01");
    ogg.extend(ogg_page(0x00, 7, &comment));
    let mut file = MemFile { data: ogg };
    assert_eq!(extract_embedded(&mut file, Codec::Ogg), Some(img));
}

#[test]
fn rejects_oversized_embedded_and_folder_covers() {
    let mut huge = fake_jpeg(1);
    huge.resize(COVER_BYTES_MAX + 16, 0x55);
    let frame = id3_frame(3, b"APIC", 0, &apic_payload(0, b"image/jpeg", 3, b"", &huge), false);
    let mut mp3 = MemFile { data: id3_tag(3, 0, &frame) };
    assert_eq!(extract_embedded(&mut mp3, Codec::Mp3), None);

    let (_, fs) = temp_fs("oversized-folder");
    write_file(&fs, "/music/Album/song.wav", b"RIFF");
    write_file(&fs, "/music/Album/folder.jpg", &huge);
    assert_eq!(find_cover(&fs, "/music/Album/song.wav", "/music", &[]), None);
}

struct NoBodyReadFile {
    header: Vec<u8>,
    body_end: u64,
    reported_size: u64,
}

impl FileRead for NoBodyReadFile {
    fn size(&self) -> u64 {
        self.reported_size
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let body_start = self.header.len() as u64;
        assert!(
            offset < body_start || offset >= self.body_end,
            "read attempted inside oversized APIC body at {offset}"
        );
        if offset >= body_start {
            return Ok(0);
        }
        let start = offset as usize;
        let take = buf.len().min(self.header.len() - start);
        buf[..take].copy_from_slice(&self.header[start..start + take]);
        Ok(take)
    }
}

#[test]
fn id3v2_skips_huge_apic_before_reading_or_allocating_body() {
    let apic_size: u32 = 50 * 1024 * 1024;
    let tag_body_len = apic_size + 10;
    let mut header = vec![b'I', b'D', b'3', 3, 0, 0];
    header.extend(encode_syncsafe(tag_body_len));
    header.extend_from_slice(b"APIC");
    header.extend(apic_size.to_be_bytes());
    header.extend([0, 0]);
    let body_end = header.len() as u64 + u64::from(apic_size);
    let mut stub = NoBodyReadFile { header, body_end, reported_size: 60 * 1024 * 1024 };
    assert_eq!(extract_embedded(&mut stub, Codec::Mp3), None);
}

#[test]
fn find_cover_prioritizes_embedded_then_folder_parent_and_reuse() {
    let (_, fs) = temp_fs("priority");
    let embedded = fake_jpeg(11);
    let sibling = fake_jpeg(22);
    let parent_art = fake_png(33);
    let mp3 = id3_tag(3, 0, &id3_frame(3, b"APIC", 0, &apic_payload(0, b"image/jpeg", 3, b"", &embedded), false));

    write_file(&fs, "/music/GTA/folder.png", &parent_art);
    write_file(&fs, "/music/GTA/Station/cover.jpg", b"not-a-valid-image");
    write_file(&fs, "/music/GTA/Station/folder.jpg", &sibling);
    write_file(&fs, "/music/GTA/Station/01.mp3", &mp3);
    write_file(&fs, "/music/GTA/Station/02.wav", b"RIFF");
    write_file(&fs, "/music/GTA/Disc2/03.wav", b"RIFF");
    write_file(&fs, "/downloads/ost/04.wav", b"RIFF");
    write_file(&fs, "/folder.jpg", &parent_art);

    // Embedded APIC beats sibling folder.jpg.
    assert_eq!(
        find_cover(&fs, "/music/GTA/Station/01.mp3", "/music", &[]),
        Some(FoundCover::Bytes(CoverBytes {
            source: CoverSource::Track("/music/GTA/Station/01.mp3".into()),
            bytes: embedded,
        }))
    );

    // Corrupt cover.jpg falls through to valid sibling folder.jpg.
    assert_eq!(
        find_cover(&fs, "/music/GTA/Station/02.wav", "/music", &[]),
        Some(FoundCover::Bytes(CoverBytes {
            source: CoverSource::File("/music/GTA/Station/folder.jpg".into()),
            bytes: sibling,
        }))
    );

    // Known cached folder file returns ReuseFile without re-reading.
    assert_eq!(
        find_cover(&fs, "/music/GTA/Station/02.wav", "/music", &["/music/gta/station/FOLDER.JPG".into()]),
        Some(FoundCover::ReuseFile("/music/GTA/Station/folder.jpg".into()))
    );

    // Subfolder without own art climbs up to parent within music_root.
    assert_eq!(
        find_cover(&fs, "/music/GTA/Disc2/03.wav", "/music", &[]),
        Some(FoundCover::Bytes(CoverBytes {
            source: CoverSource::File("/music/GTA/folder.png".into()),
            bytes: parent_art,
        }))
    );

    // Track outside music_root never climbs above its own folder.
    assert_eq!(find_cover(&fs, "/downloads/ost/04.wav", "/music", &[]), None);
}

#[test]
fn decoded_cover_falls_back_from_corrupt_embedded_and_folder_candidates_to_parents() {
    let (_, fs) = temp_fs("decode-fallback-chain");
    // Valid JPEG magic; tag 0xFF simulates decode rejection.
    let bad_embedded = fake_jpeg(0xFF);
    let bad_cover = fake_jpeg(0xFF);
    let good_sibling = fake_jpeg(0x21);
    let good_parent = fake_png(0x32);

    let mp3 = id3_tag(3, 0, &id3_frame(3, b"APIC", 0, &apic_payload(0, b"image/jpeg", 3, b"", &bad_embedded), false));
    write_file(&fs, "/music/Band/Album/01.mp3", &mp3);
    write_file(&fs, "/music/Band/Album/cover.jpg", &bad_cover);
    write_file(&fs, "/music/Band/Album/folder.jpg", &good_sibling);

    let decode_tag = |bytes: &[u8]| -> Option<u8> {
        let tag = match bytes {
            [0xFF, 0xD8, ..] => *bytes.get(14)?,
            [0x89, b'P', b'N', b'G', ..] => *bytes.get(8)?,
            _ => return None,
        };
        (tag != 0xFF).then_some(tag)
    };

    // Corrupt embedded and cover.jpg fall back to sibling folder.jpg.
    let mut cache = FolderCoverCache::default();
    let res = find_cover_cached_decoded(&fs, "/music/Band/Album/01.mp3", "/music", &[], &mut cache, None, decode_tag);
    assert_eq!(
        res,
        Some(DecodedCover::Decoded { source: CoverSource::File("/music/Band/Album/folder.jpg".into()), art: 0x21 })
    );
    assert_eq!(cache.lookup("/music/Band/Album"), Some(FolderCover::File("/music/Band/Album/folder.jpg".into())));

    // All corrupt local candidates fall back to valid parent folder.jpg.
    write_file(&fs, "/music/Band/Disc2/01.wav", b"RIFF");
    write_file(&fs, "/music/Band/Disc2/cover.jpg", &bad_cover);
    write_file(&fs, "/music/Band/Disc2/folder.jpg", &bad_cover);
    write_file(&fs, "/music/Band/folder.png", &good_parent);
    let from_parent =
        find_cover_cached_decoded(&fs, "/music/Band/Disc2/01.wav", "/music", &[], &mut cache, None, decode_tag);
    assert_eq!(
        from_parent,
        Some(DecodedCover::Decoded { source: CoverSource::File("/music/Band/folder.png".into()), art: 0x32 })
    );
    assert_eq!(cache.lookup("/music/Band/Disc2"), Some(FolderCover::File("/music/Band/folder.png".into())));

    // Negative cache is recorded only when all candidates fail.
    write_file(&fs, "/music/Dead/Sub/01.wav", b"RIFF");
    write_file(&fs, "/music/Dead/Sub/cover.jpg", &bad_cover);
    write_file(&fs, "/music/Dead/folder.jpg", &bad_cover);
    let none = find_cover_cached_decoded(&fs, "/music/Dead/Sub/01.wav", "/music", &[], &mut cache, None, decode_tag);
    assert_eq!(none, None);
    assert_eq!(cache.lookup("/music/Dead/Sub"), Some(FolderCover::None));
}
