use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use super::super::*;
use super::{MemFile, encode_base64, fake_jpeg, flac_picture_body, temp_fs, write_file};
use crate::host::HostFs;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};
use crate::tests::waiting::{LONG, PATIENCE, at_once, is_silent};

fn write_raw_ogg_page(out: &mut Vec<u8>, flags: u8, serial: u32, lacing: &[u8], body: &[u8]) {
    let mut head = [0u8; 27];
    head[..4].copy_from_slice(b"OggS");
    head[5] = flags;
    head[14..18].copy_from_slice(&serial.to_le_bytes());
    head[26] = lacing.len() as u8;
    out.extend_from_slice(&head);
    out.extend_from_slice(lacing);
    out.extend_from_slice(body);
}

/// Packs a Vorbis comment packet across 4 KiB OGG pages.
fn ogg_with_comment_entries(vendor: &[u8], entries: &[&[u8]]) -> Vec<u8> {
    let serial = 0x1357_2468u32;
    let mut comment = b"\x03vorbis".to_vec();
    comment.extend((vendor.len() as u32).to_le_bytes());
    comment.extend_from_slice(vendor);
    comment.extend((entries.len() as u32).to_le_bytes());
    for entry in entries {
        comment.extend((entry.len() as u32).to_le_bytes());
        comment.extend_from_slice(entry);
    }
    comment.push(1);

    let ident = b"\x01vorbis\0\0\0\0\x02\x44\xac\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x88\x01";
    let mut out = Vec::new();
    write_raw_ogg_page(&mut out, 0x02, serial, &[ident.len() as u8], ident);

    let page_chunk = 16 * 255;
    let mut offset = 0usize;
    while offset + page_chunk < comment.len() {
        let flags = u8::from(offset != 0);
        write_raw_ogg_page(&mut out, flags, serial, &[255u8; 16], &comment[offset..offset + page_chunk]);
        offset += page_chunk;
    }
    let rem = &comment[offset..];
    let mut lacing = Vec::new();
    let mut left = rem.len();
    while left >= 255 {
        lacing.push(255u8);
        left -= 255;
    }
    lacing.push(left as u8);
    let flags = u8::from(offset != 0);
    write_raw_ogg_page(&mut out, flags, serial, &lacing, rem);
    out
}

#[test]
fn extracts_900kib_ogg_embedded_cover_and_rejects_oversized_or_malformed() {
    let mut big_jpg = fake_jpeg(0x42);
    big_jpg.resize(900 * 1024, 0xAB);
    let big_b64 = encode_base64(&flac_picture_body(3, b"image/jpeg", b"front", &big_jpg));
    let mut filler = b"CUSTOM_NOTE=".to_vec();
    filler.resize(40 * 1024, b'X');
    let pic_entry = format!("METADATA_BLOCK_PICTURE={big_b64}");

    let ogg = ogg_with_comment_entries(
        b"kgb-ogg-vendor",
        &[b"TITLE=Long Voyage", &filler, b"METADATA_BLOCK_PICTURE=!!!not-base64!!!", pic_entry.as_bytes()],
    );
    let mut file = MemFile { data: ogg };
    assert_eq!(extract_embedded(&mut file, Codec::Ogg), Some(big_jpg));

    // Decoded cover over 2 MiB is rejected cleanly.
    let mut oversized = fake_jpeg(0x99);
    oversized.resize(COVER_BYTES_MAX + 32, 0xCD);
    let over_b64 = encode_base64(&flac_picture_body(3, b"image/jpeg", b"huge", &oversized));
    let over_entry = format!("METADATA_BLOCK_PICTURE={over_b64}");
    let mut over_file = MemFile { data: ogg_with_comment_entries(b"kgb", &[over_entry.as_bytes()]) };
    assert_eq!(extract_embedded(&mut over_file, Codec::Ogg), None);

    // Corrupt FLAC picture header is rejected cleanly.
    let bad_hdr_b64 = encode_base64(&[0, 0, 0, 3, 0xFF, 0xFF, 0xFF, 0xFF]);
    let bad_entry = format!("METADATA_BLOCK_PICTURE={bad_hdr_b64}");
    let mut bad_file = MemFile { data: ogg_with_comment_entries(b"kgb", &[bad_entry.as_bytes()]) };
    assert_eq!(extract_embedded(&mut bad_file, Codec::Ogg), None);
}

pub(super) struct CountingFs {
    pub(super) inner: HostFs,
    stats: AtomicUsize,
    lists: AtomicUsize,
    opens: AtomicUsize,
}

impl CountingFs {
    pub(super) fn new(name: &str) -> CountingFs {
        let (_, inner) = temp_fs(name);
        CountingFs { inner, stats: AtomicUsize::new(0), lists: AtomicUsize::new(0), opens: AtomicUsize::new(0) }
    }

    pub(super) fn reset(&self) {
        self.stats.store(0, Ordering::Relaxed);
        self.lists.store(0, Ordering::Relaxed);
        self.opens.store(0, Ordering::Relaxed);
    }

    pub(super) fn counts(&self) -> (usize, usize, usize) {
        (self.stats.load(Ordering::Relaxed), self.lists.load(Ordering::Relaxed), self.opens.load(Ordering::Relaxed))
    }
}

impl Fs for CountingFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.stats.fetch_add(1, Ordering::Relaxed);
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.lists.fetch_add(1, Ordering::Relaxed);
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.opens.fetch_add(1, Ordering::Relaxed);
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

#[test]
fn folder_cover_uses_single_list_per_dir_caches_misses_invalidates_and_reuses() {
    let fs = CountingFs::new("cover-folder-cache");
    write_file(&fs.inner, "/music/A/B/C/01.wav", b"RIFF");
    write_file(&fs.inner, "/music/A/B/C/02.wav", b"RIFF");
    write_file(&fs.inner, "/music/A/B/C/03.wav", b"RIFF");
    write_file(&fs.inner, "/music/Album/01.wav", b"RIFF");
    write_file(&fs.inner, "/music/Album/02.wav", b"RIFF");
    let album_art = fake_jpeg(7);
    write_file(&fs.inner, "/music/Album/folder.jpg", &album_art);

    let mut cache = FolderCoverCache::default();

    // Coverless nested folder does one list per ancestor, zero stats.
    fs.reset();
    assert_eq!(find_cover_cached(&fs, "/music/A/B/C/01.wav", "/music", &[], &mut cache), None);
    assert_eq!(fs.counts(), (0, 4, 0), "4 ancestor dirs listed once each, 0 stats");

    // Next tracks in same coverless folder do zero probes.
    fs.reset();
    assert_eq!(find_cover_cached(&fs, "/music/A/B/C/02.wav", "/music", &[], &mut cache), None);
    assert_eq!(find_cover_cached(&fs, "/music/A/B/C/03.wav", "/music", &[], &mut cache), None);
    assert_eq!(fs.counts(), (0, 0, 0), "negative folder cache eliminates all probes");

    // Unrelated invalidation keeps cache; direct invalidation picks up art.
    let fresh_art = fake_jpeg(19);
    write_file(&fs.inner, "/music/A/B/C/folder.jpg", &fresh_art);
    cache.invalidate_path("/music/Other/folder.jpg", "/music");
    fs.reset();
    assert_eq!(find_cover_cached(&fs, "/music/A/B/C/02.wav", "/music", &[], &mut cache), None);
    assert_eq!(fs.counts(), (0, 0, 0), "unrelated invalidation keeps negative entry");

    cache.invalidate_path("/music/A/B/C/folder.jpg", "/music");
    fs.reset();
    assert_eq!(
        find_cover_cached(&fs, "/music/A/B/C/02.wav", "/music", &[], &mut cache),
        Some(FoundCover::Bytes(CoverBytes {
            source: CoverSource::File("/music/A/B/C/folder.jpg".into()),
            bytes: fresh_art
        }))
    );
    assert_eq!(fs.counts(), (0, 1, 1), "invalidated folder re-listed once and read once");

    // Shared folder cover reuses cached file with zero probes.
    fs.reset();
    assert_eq!(
        find_cover_cached(&fs, "/music/Album/01.wav", "/music", &[], &mut cache),
        Some(FoundCover::Bytes(CoverBytes {
            source: CoverSource::File("/music/Album/folder.jpg".into()),
            bytes: album_art
        }))
    );
    assert_eq!(fs.counts(), (0, 1, 1));

    fs.reset();
    let known = vec!["/music/Album/folder.jpg".to_string()];
    assert_eq!(
        find_cover_cached(&fs, "/music/Album/02.wav", "/music", &known, &mut cache),
        Some(FoundCover::ReuseFile("/music/Album/folder.jpg".into()))
    );
    assert_eq!(fs.counts(), (0, 0, 0), "shared folder cover reused with zero syscalls");
}

#[test]
fn folder_cache_stays_bounded_and_parent_invalidation_evicts_descendants() {
    let mut cache = FolderCoverCache::default();
    for idx in 0..(FOLDER_CACHE_MAX + 8) {
        cache.remember(format!("/music/Album{idx:03}"), FolderCover::None);
    }
    assert_eq!(cache.len(), FOLDER_CACHE_MAX);
    assert_eq!(cache.lookup("/music/Album000"), None, "oldest entry evicted");
    assert_eq!(cache.lookup(&format!("/music/Album{:03}", FOLDER_CACHE_MAX + 7)), Some(FolderCover::None));

    cache.remember("/music/Root/Sub".into(), FolderCover::File("/music/Root/folder.jpg".into()));
    cache.invalidate_path("/music/Root/cover.jpg", "/music");
    assert_eq!(cache.lookup("/music/Root/Sub"), None, "parent change evicts child");
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn audio_prime_wait_skips_when_idle_and_cancels_early_when_active() {
    let idle = AtomicBool::new(false);
    let cancel = CoverCancel::default();
    assert!(at_once(|| wait_audio_prime(Some(&idle), &cancel, LONG)), "idle audio is not waited for");

    let active = AtomicBool::new(true);
    assert!(wait_audio_prime(Some(&active), &cancel, Duration::from_millis(1)), "the wait ends by itself");
    let signal = Arc::new(CoverCancel::default());
    let (waiting, (ended, ends)) = (signal.clone(), mpsc::channel());
    let waiter = std::thread::spawn(move || ended.send(wait_audio_prime(Some(&active), &waiting, LONG)).unwrap());
    assert!(is_silent(&ends), "playing audio is waited for");
    signal.cancel();
    assert_eq!(ends.recv_timeout(PATIENCE), Ok(false), "a cancel ends the wait early");
    waiter.join().unwrap();
}

/// Packs a comment packet using custom page sizes.
fn ogg_with_chunk_size(vendor: &[u8], entries: &[&[u8]], page_chunk: usize) -> Vec<u8> {
    let serial = 0x2468_1357u32;
    let mut comment = b"\x03vorbis".to_vec();
    comment.extend((vendor.len() as u32).to_le_bytes());
    comment.extend_from_slice(vendor);
    comment.extend((entries.len() as u32).to_le_bytes());
    for entry in entries {
        comment.extend((entry.len() as u32).to_le_bytes());
        comment.extend_from_slice(entry);
    }
    comment.push(1);

    let ident = b"\x01vorbis\0\0\0\0\x02\x44\xac\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x88\x01";
    let mut out = Vec::new();
    write_raw_ogg_page(&mut out, 0x02, serial, &[ident.len() as u8], ident);

    let mut offset = 0usize;
    while offset < comment.len() {
        let end = (offset + page_chunk).min(comment.len());
        let is_last = end == comment.len();
        let slice = &comment[offset..end];
        let mut lacing = Vec::new();
        let mut left = slice.len();
        while left >= 255 {
            lacing.push(255u8);
            left -= 255;
        }
        if is_last || left > 0 {
            lacing.push(left as u8);
        }
        let flags = u8::from(offset != 0);
        write_raw_ogg_page(&mut out, flags, serial, &lacing, slice);
        offset = end;
    }
    out
}

#[test]
fn extracts_ogg_cover_priority_padding_split_unpadded_near_2mib_and_fallback() {
    let back = fake_jpeg(0x11);
    let leaflet = fake_jpeg(0x22);
    let front = fake_jpeg(0x33);
    let back_entry =
        format!("METADATA_BLOCK_PICTURE={}", encode_base64(&flac_picture_body(4, b"image/jpeg", b"", &back)));
    let leaflet_entry =
        format!("METADATA_BLOCK_PICTURE={}", encode_base64(&flac_picture_body(5, b"image/jpeg", b"", &leaflet)));
    let front_entry =
        format!("METADATA_BLOCK_PICTURE={}", encode_base64(&flac_picture_body(3, b"image/jpeg", b"", &front)));

    // Non-front followed by non-front and front selects front.
    let ogg_front =
        ogg_with_comment_entries(b"kgb", &[back_entry.as_bytes(), leaflet_entry.as_bytes(), front_entry.as_bytes()]);
    assert_eq!(extract_embedded(&mut MemFile { data: ogg_front }, Codec::Ogg), Some(front.clone()));

    // Non-front followed by another non-front keeps first fallback.
    let ogg_back = ogg_with_comment_entries(b"kgb", &[back_entry.as_bytes(), leaflet_entry.as_bytes()]);
    assert_eq!(extract_embedded(&mut MemFile { data: ogg_back }, Codec::Ogg), Some(back.clone()));

    // Non-whitespace characters after Base64 padding are rejected.
    let mut padded = encode_base64(&flac_picture_body(3, b"image/jpeg", b"ab", &front));
    assert!(padded.ends_with("=="), "expected padded base64");
    padded.push_str("ABCD");
    let bad_pad_entry = format!("METADATA_BLOCK_PICTURE={padded}");
    let ogg_bad_pad = ogg_with_comment_entries(b"kgb", &[bad_pad_entry.as_bytes()]);
    assert_eq!(extract_embedded(&mut MemFile { data: ogg_bad_pad }, Codec::Ogg), None);

    // Base64 split across OGG pages at non-4-byte boundaries decodes cleanly.
    let mut split_img = fake_jpeg(0x44);
    split_img.resize(1024, 0x5C);
    let split_entry =
        format!("METADATA_BLOCK_PICTURE={}", encode_base64(&flac_picture_body(3, b"image/jpeg", b"", &split_img)));
    let split = ogg_with_chunk_size(b"kgb", &[split_entry.as_bytes()], 255);
    assert_eq!(extract_embedded(&mut MemFile { data: split }, Codec::Ogg), Some(split_img));

    // Unpadded Base64 near 2 MiB extracts without reallocation overflow.
    for size in [COVER_BYTES_MAX - 1, COVER_BYTES_MAX] {
        let mut near_2m = fake_jpeg(0x77);
        near_2m.resize(size, 0x5A);
        let body = flac_picture_body(3, b"image/jpeg", b"", &near_2m);
        assert_ne!(body.len() % 3, 0, "ensure unpadded base64 has remainder");
        let unpadded = encode_base64(&body).trim_end_matches('=').to_string();
        let near_entry = format!("METADATA_BLOCK_PICTURE={unpadded}");
        let ogg_near = ogg_with_comment_entries(b"kgb", &[near_entry.as_bytes()]);
        assert_eq!(extract_embedded(&mut MemFile { data: ogg_near }, Codec::Ogg), Some(near_2m));
    }

    // Trailing damage after a valid fallback still preserves fallback.
    let mut long_tail = b"TITLE=".to_vec();
    long_tail.resize(600, b'T');
    let mut damaged_tail = ogg_with_chunk_size(b"kgb", &[back_entry.as_bytes(), &long_tail], 255);
    let cut = damaged_tail.len() - 4;
    damaged_tail.truncate(cut);
    assert_eq!(extract_embedded(&mut MemFile { data: damaged_tail }, Codec::Ogg), Some(back));
}

#[test]
fn folder_scan_stops_early_on_valid_cover_and_falls_back_when_corrupt_comes_first() {
    struct OrderedFs {
        entries: Vec<(&'static str, Vec<u8>)>,
        list_calls: AtomicUsize,
        yielded: AtomicUsize,
    }

    impl Fs for OrderedFs {
        fn stat(&self, _path: &str) -> io::Result<Entry> {
            Err(io::Error::from(io::ErrorKind::NotFound))
        }
        fn list(&self, _path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
            self.list_calls.fetch_add(1, Ordering::Relaxed);
            for (name, bytes) in &self.entries {
                self.yielded.fetch_add(1, Ordering::Relaxed);
                let entry = Entry {
                    name: (*name).to_string(),
                    is_folder: false,
                    size: bytes.len() as u64,
                    mtime: None,
                    is_hidden: false,
                };
                if !each(entry) {
                    break;
                }
            }
            Ok(())
        }
        fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
            let name = paths::name(path);
            let (_, bytes) = self
                .entries
                .iter()
                .find(|(entry, _)| entry.eq_ignore_ascii_case(name))
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
            Ok(Box::new(MemFile { data: bytes.clone() }))
        }
        fn create(&self, _path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            Err(io::Error::from(io::ErrorKind::Unsupported))
        }
        fn append(&self, _path: &str, _size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
            Err(io::Error::from(io::ErrorKind::Unsupported))
        }
        fn mkdir(&self, _path: &str) -> io::Result<()> {
            Err(io::Error::from(io::ErrorKind::Unsupported))
        }
        fn remove_file(&self, _path: &str) -> io::Result<()> {
            Err(io::Error::from(io::ErrorKind::Unsupported))
        }
        fn remove_dir(&self, _path: &str) -> io::Result<()> {
            Err(io::Error::from(io::ErrorKind::Unsupported))
        }
        fn rename(&self, _from: &str, _to: &str) -> io::Result<()> {
            Err(io::Error::from(io::ErrorKind::Unsupported))
        }
        fn space(&self) -> io::Result<Space> {
            Ok(Space::default())
        }
    }

    // Valid cover.jpg yielded first stops listing immediately.
    let valid_cover = fake_jpeg(1);
    let fallback_art = fake_jpeg(2);
    let early = OrderedFs {
        entries: vec![
            ("cover.jpg", valid_cover.clone()),
            ("01.wav", b"RIFF".to_vec()),
            ("folder.jpg", fallback_art.clone()),
        ],
        list_calls: AtomicUsize::new(0),
        yielded: AtomicUsize::new(0),
    };
    assert_eq!(
        find_cover(&early, "/music/Album/01.wav", "/music", &[]),
        Some(FoundCover::Bytes(CoverBytes {
            source: CoverSource::File("/music/Album/cover.jpg".into()),
            bytes: valid_cover
        }))
    );
    assert_eq!((early.list_calls.load(Ordering::Relaxed), early.yielded.load(Ordering::Relaxed)), (1, 1));

    // Corrupt cover.jpg yielded before valid folder.jpg falls back cleanly.
    let corrupt_first = OrderedFs {
        entries: vec![("cover.jpg", b"not-a-valid-image".to_vec()), ("folder.jpg", fallback_art.clone())],
        list_calls: AtomicUsize::new(0),
        yielded: AtomicUsize::new(0),
    };
    assert_eq!(
        find_cover(&corrupt_first, "/music/Album/01.wav", "/music", &[]),
        Some(FoundCover::Bytes(CoverBytes {
            source: CoverSource::File("/music/Album/folder.jpg".into()),
            bytes: fallback_art
        }))
    );
}
