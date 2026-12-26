//! The job across formats, on a stand-in card.
#![expect(clippy::unwrap_used, reason = "a failure here fails the test")]

use std::io::Cursor;
use std::path::PathBuf;

use sevenz_rust2::encoder_options::{Lzma2Options, LzmaOptions};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderConfiguration};

use super::*;
use crate::config::Settings;
use crate::host::HostFs;

mod chains;
mod cuts;
mod growing;

/// A fresh card holding one file.
pub(super) fn card(test: &str, name: &str, contents: &[u8]) -> (PathBuf, HostFs, Arc<State>) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/archive-unit").join(test);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(name), contents).unwrap();
    (root.clone(), HostFs::new(&root).unwrap(), State::new(Settings::default()))
}

/// Extracts on a card that refuses nothing.
pub(super) fn extract(fs: &dyn Fs, state: &Arc<State>, archive: &str, how: Unpack, reach: Reach) {
    super::extract(fs, fs, state, archive, how, reach);
}

pub(super) fn last(state: &State) -> String {
    state.with_log_since(0, |mut fresh| {
        fresh.lines.next_back().map_or_default(|line| line.text(lang::Language::DEFAULT.locale()))
    })
}

pub(super) fn pattern(bytes: u32) -> Vec<u8> {
    (0..bytes).map(|n| (n % 251) as u8 ^ (n / 4096) as u8).collect()
}

/// A 7z file with a folder and two members.
pub(super) fn seven_zip(large: &[u8], dictionary_bytes: u32) -> Vec<u8> {
    let mut options = Lzma2Options::from_level(1);
    options.set_dictionary_size(dictionary_bytes);
    seven_zip_packed(large, vec![options.into()])
}

fn seven_zip_packed(large: &[u8], methods: Vec<EncoderConfiguration>) -> Vec<u8> {
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    writer.set_content_methods(methods);
    writer.push_archive_entry::<&[u8]>(ArchiveEntry::new_directory("empty"), None).unwrap();
    writer.push_archive_entry(ArchiveEntry::new_file("docs/read me.txt"), Some(&b"seven"[..])).unwrap();
    writer.push_archive_entry(ArchiveEntry::new_file("deep/er/big.bin"), Some(large)).unwrap();
    writer.finish().unwrap().into_inner()
}

/// A 7z of its packed streams and its header.
pub(super) fn framed(packed: &[u8], header: &[u8]) -> Vec<u8> {
    let lengths = [(packed.len() as u64).to_le_bytes(), (header.len() as u64).to_le_bytes()].concat();
    let start = [&lengths[..], &crc32fast::hash(header).to_le_bytes()].concat();
    let signature = b"7z\xBC\xAF\x27\x1C\x00\x04";
    [&signature[..], &crc32fast::hash(&start).to_le_bytes(), &start, packed, header].concat()
}

#[test]
#[expect(clippy::disallowed_methods, reason = "bounded-stack host test")]
fn extracts_7z_on_a_small_stack() {
    let large = pattern(900_000);
    let (root, fs, state) = card("7z", "pack.7z", &seven_zip(&large, 1 << 20));
    // The console's job threads have 128 KiB of stack.
    let job = std::thread::Builder::new().stack_size(128 * 1024);
    let (thread_fs, thread_state) = (fs, state.clone());
    job.spawn(move || extract(&thread_fs, &thread_state, "/pack.7z", Unpack::default(), Reach::Anywhere))
        .unwrap()
        .join()
        .unwrap();
    assert!(last(&state).ends_with("EXTRACT pack.7z 878.9K"), "{}", last(&state));
    assert_eq!(std::fs::read(root.join("pack/docs/read me.txt")).unwrap(), b"seven");
    assert_eq!(std::fs::read(root.join("pack/deep/er/big.bin")).unwrap(), large);
    assert!(root.join("pack/empty").is_dir() && state.transfers().is_empty());
}

#[test]
fn refuses_7z_that_needs_more_memory_than_is_free() {
    let (root, fs, state) = card("7z-memory", "pack.7z", &seven_zip(&pattern(50_000), 16 << 20));
    extract_with_budget(&fs, &fs, &state, "/pack.7z", 12 << 20, Unpack::default(), Reach::Anywhere);
    let refusal = "dictionary 16.0M too big, repack at 8.0M or ZIP";
    assert!(last(&state).ends_with(&format!("EXTRACT pack.7z: {refusal}")), "{}", last(&state));
    // Here even the list of files is too large.
    extract_with_budget(&fs, &fs, &state, "/pack.7z", 4 << 20, Unpack::default(), Reach::Anywhere);
    let line = last(&state);
    assert!(line.contains("too big, repack at 2.0M or ZIP"), "{line}");
    assert!(!root.join("pack").exists());
    extract_with_budget(&fs, &fs, &state, "/pack.7z", 32 << 20, Unpack::default(), Reach::Anywhere);
    assert!(last(&state).ends_with("EXTRACT pack.7z 48.8K"), "{}", last(&state));
}

#[test]
fn extracts_rar_that_fits_and_refuses_one_that_does_not() {
    let large = pattern(300_000);
    let mut builder = rar_codec::ArchiveBuilder::new();
    builder.add_stored("docs/read me.txt", b"roshal").unwrap();
    builder.add_stored("deep/er/big.bin", &large).unwrap();
    let (root, fs, state) = card("rar", "pack.rar", &builder.finish());
    extract_with_budget(&fs, &fs, &state, "/pack.rar", 400_000, Unpack::default(), Reach::Anywhere);
    let line = last(&state);
    assert!(line.ends_with("EXTRACT pack.rar: too large to unpack here, repack as ZIP or 7z"), "{line}");
    assert!(!root.join("pack").exists());
    extract(&fs, &state, "/pack.rar", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).ends_with("EXTRACT pack.rar 293.0K"), "{}", last(&state));
    assert_eq!(std::fs::read(root.join("pack/docs/read me.txt")).unwrap(), b"roshal");
    assert_eq!(std::fs::read(root.join("pack/deep/er/big.bin")).unwrap(), large);
}

#[test]
fn inspects_7z_and_judges_its_largest_dictionary() {
    let (_, fs, _) = card("7z-inspect", "pack.7z", &seven_zip(&pattern(50_000), 16 << 20));
    let contents = Some(Contents { files: 2, bytes: 50_005 });
    let roomy = inspect_with_budget(&fs, "/pack.7z", 32 << 20).unwrap();
    assert_eq!(roomy, Inspection { contents, refusal: None });
    // The decoder needs a little more than its dictionary.
    let tight = inspect_with_budget(&fs, "/pack.7z", 16 << 20).unwrap();
    let refusal = Refusal::SmallerDictionary { dictionary: 16 << 20, advised: 8 << 20 };
    assert_eq!(tight, Inspection { contents, refusal: Some(refusal) });
    let unread = inspect_with_budget(&fs, "/pack.7z", 4 << 20).unwrap();
    assert!(unread.contents.is_none() && matches!(unread.refusal, Some(Refusal::SmallerDictionary { .. })));
    // The older LZMA writes its dictionary size in four bytes.
    let mut options = LzmaOptions::from_level(1);
    options.set_dictionary_size(24 << 20);
    let (_, fs, state) = card("lzma-inspect", "old.7z", &seven_zip_packed(b"first LZMA", vec![options.into()]));
    let refused = inspect_with_budget(&fs, "/old.7z", 12 << 20).unwrap().refusal;
    assert_eq!(refused, Some(Refusal::SmallerDictionary { dictionary: 24 << 20, advised: 8 << 20 }));
    extract_with_budget(&fs, &fs, &state, "/old.7z", 12 << 20, Unpack::default(), Reach::Anywhere);
    let line = last(&state);
    assert!(line.ends_with("EXTRACT old.7z: dictionary 24.0M too big, repack at 8.0M or ZIP"), "{line}");
    assert!(inspect_with_budget(&fs, "/old.7z", 32 << 20).unwrap().refusal.is_none());
}

#[test]
fn advises_a_dictionary_between_one_and_sixteen_megabytes() {
    let advised = |budget: u64| match Refusal::dictionary(1 << 30, budget) {
        Refusal::SmallerDictionary { advised, .. } => advised >> 20,
        Refusal::AnotherFormat { .. } => 0,
    };
    assert_eq!([0, 4 << 20, 12 << 20, 20 << 20, 48 << 20].map(advised), [1, 2, 8, 16, 16]);
}

#[test]
fn inspects_rar_and_says_what_size_would_fit() {
    let mut builder = rar_codec::ArchiveBuilder::new();
    builder.add_stored("docs/read me.txt", b"roshal").unwrap();
    builder.add_stored("deep/er/big.bin", &pattern(300_000)).unwrap();
    let archive = builder.finish();
    let size = archive.len() as u64;
    let (_, fs, _) = card("rar-inspect", "pack.rar", &archive);
    let contents = Some(Contents { files: 2, bytes: 300_006 });
    assert_eq!(inspect(&fs, "/pack.rar").unwrap(), Inspection { contents, refusal: None });
    // Read, but its largest member is too large beside it.
    let refusal = Some(Refusal::AnotherFormat { size, advised: 1 << 20 });
    assert_eq!(inspect_with_budget(&fs, "/pack.rar", 400_000).unwrap(), Inspection { contents, refusal });
    // Too large to read: its contents stay unknown.
    assert_eq!(inspect_with_budget(&fs, "/pack.rar", 100_000).unwrap(), Inspection { contents: None, refusal });
    let advised = |size: u64, needed: u64| match Refusal::held(size << 20, needed << 20, 48 << 20) {
        Refusal::AnotherFormat { advised, .. } => advised >> 20,
        Refusal::SmallerDictionary { .. } => 0,
    };
    assert_eq!((advised(60, 120), advised(30, 54), advised(1, 4000)), (24, 26, 1));
}

#[test]
fn a_rar_folder_may_show_only_by_its_contents() {
    let mut builder = rar_codec::ArchiveBuilder::new();
    builder.add_stored("docs", b"").unwrap();
    builder.add_stored("docs/deep/a.txt", b"inner").unwrap();
    builder.add_stored("empty.txt", b"").unwrap();
    let (root, fs, state) = card("rar-folders", "pack.rar", &builder.finish());
    assert_eq!(inspect(&fs, "/pack.rar").unwrap().contents, Some(Contents { files: 2, bytes: 5 }));
    extract(&fs, &state, "/pack.rar", Unpack::default(), Reach::Anywhere);
    assert!(root.join("pack/docs").is_dir() && root.join("pack/empty.txt").is_file());
    assert_eq!(std::fs::read(root.join("pack/docs/deep/a.txt")).unwrap(), b"inner");
}

#[test]
fn inspects_fixtures_and_names_where_they_unpack() {
    let (_, fs, _) = card("rar-fixture-inspect", "pack.rar", include_bytes!("fixtures/rar5-solid.rar"));
    let contents = Some(Contents { files: 3, bytes: 126_000 });
    assert_eq!(inspect(&fs, "/pack.rar").unwrap(), Inspection { contents, refusal: None });
    let (_, fs, _) = card("rar-locked-inspect", "pack.rar", include_bytes!("fixtures/rar5-locked.rar"));
    assert_eq!(Failure::of_io(&inspect(&fs, "/pack.rar").unwrap_err()), Failure::ArchiveEncrypted);
    assert_eq!(Failure::of_io(&inspect(&fs, "/pack.tar").unwrap_err()), Failure::NotAnArchive);
    assert_eq!(Unpack::target("/Themes/Night sky (10020).7z"), "/Themes/Night sky (10020)");
    assert_eq!(
        (Unpack::target("/pack.zip"), Unpack::target("/no extension")),
        ("/pack".to_string(), "/no extension".to_string())
    );
}

/// What the compressed fixtures hold, by name.
pub(super) fn fixture_files() -> [(&'static str, Vec<u8>); 3] {
    let step = |seed: &mut u32| {
        *seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        Some((*seed >> 16) as u8)
    };
    // The text packed in the RAR fixtures, byte for byte.
    let words = "hub3d extracts archives on the console. ".repeat(1500).into_bytes();
    let noise = std::iter::successors(Some(2026u32), |seed| Some(*seed)).scan(2026u32, |seed, _| step(seed));
    [("docs/words.txt", words), ("data.bin", pattern(60_000)), ("noise.bin", noise.take(6000).collect())]
}

#[test]
fn extracts_compressed_rar_made_by_another_tool() {
    let fixtures: [(&str, &[u8]); 3] = [
        ("rar5", include_bytes!("fixtures/rar5.rar")),
        ("rar5-solid", include_bytes!("fixtures/rar5-solid.rar")),
        ("rar4", include_bytes!("fixtures/rar4.rar")),
    ];
    for (name, archive) in fixtures {
        let (root, fs, state) = card(name, "pack.rar", archive);
        extract(&fs, &state, "/pack.rar", Unpack::default(), Reach::Anywhere);
        assert!(last(&state).ends_with("EXTRACT pack.rar 123.0K"), "{name}: {}", last(&state));
        for (path, contents) in fixture_files() {
            assert!(std::fs::read(root.join("pack").join(path)).unwrap() == contents, "{name}: {path}");
        }
    }
    let (root, fs, state) = card("rar5-locked", "pack.rar", include_bytes!("fixtures/rar5-locked.rar"));
    extract(&fs, &state, "/pack.rar", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).ends_with(": encrypted archive"), "{}", last(&state));
    assert!(!root.join("pack").exists());
}

#[test]
fn knows_archives_by_name_and_refuses_the_rest() {
    assert_eq!(Format::of("a.ZIP"), Some(Format::Zip));
    assert_eq!(Format::of("b.7z"), Some(Format::SevenZip));
    assert_eq!(Format::of("c.part1.Rar"), Some(Format::Rar));
    assert_eq!(Format::of("d.tar"), None);
    let (root, fs, state) = card("mislabelled", "text.7z", b"plain text that only claims to be an archive");
    extract(&fs, &state, "/text.7z", Unpack::default(), Reach::Anywhere);
    assert!(last(&state).ends_with(": not an archive"), "{}", last(&state));
    assert!(!root.join("text").exists());
}

type WriteLog = Arc<std::sync::Mutex<std::collections::HashMap<String, Vec<(u64, usize)>>>>;

/// Records per-file `(offset, length)` writes and each `stat`.
struct RecordingFs {
    inner: HostFs,
    writes: WriteLog,
    looks: std::sync::Mutex<Vec<String>>,
}

impl RecordingFs {
    fn new(inner: HostFs) -> RecordingFs {
        RecordingFs { inner, writes: Arc::default(), looks: std::sync::Mutex::default() }
    }
}

struct RecordingWriter {
    path: String,
    offset: u64,
    inner: Box<dyn FileWrite>,
    writes: WriteLog,
}

impl FileWrite for RecordingWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        self.writes.lock().unwrap().entry(self.path.clone()).or_default().push((self.offset, buffer.len()));
        self.offset += buffer.len() as u64;
        self.inner.write(buffer)
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        self.inner.finish()
    }
}

impl Fs for RecordingFs {
    fn stat(&self, path: &str) -> io::Result<crate::platform::Entry> {
        self.looks.lock().unwrap().push(path.into());
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(crate::platform::Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let inner = self.inner.create(path, size)?;
        Ok(Box::new(RecordingWriter { path: path.into(), offset: 0, inner, writes: self.writes.clone() }))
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
    fn space(&self) -> io::Result<crate::platform::Space> {
        self.inner.space()
    }
}

fn assert_file_aligned(writes: &[(u64, usize)], total: usize) {
    let mut at = 0u64;
    for &(offset, len) in writes {
        assert_eq!(offset, at);
        at += len as u64;
    }
    assert_eq!(at, total as u64);
    for &(offset, len) in &writes[..writes.len().saturating_sub(1)] {
        assert_eq!(offset % BUFFER_SIZE as u64, 0, "misaligned archive write at {offset}");
        assert_eq!(len, BUFFER_SIZE, "short mid-stream archive write: {len}");
    }
    if let Some(&(offset, len)) = writes.last() {
        assert_eq!(offset % BUFFER_SIZE as u64, 0);
        assert!(len > 0 && len <= BUFFER_SIZE);
    }
}

/// Builds a single-entry deflated ZIP in memory.
fn deflated_zip(name: &str, data: &[u8]) -> Vec<u8> {
    let packed = miniz_oxide::deflate::compress_to_vec(data, 6);
    let mut fields = Vec::new();
    fields.extend(0u16.to_le_bytes());
    fields.extend(8u16.to_le_bytes());
    fields.extend([0; 4]);
    fields.extend(crc32fast::hash(data).to_le_bytes());
    fields.extend((packed.len() as u32).to_le_bytes());
    fields.extend((data.len() as u32).to_le_bytes());
    fields.extend((name.len() as u16).to_le_bytes());
    fields.extend(0u16.to_le_bytes());
    let mut bytes = Vec::new();
    bytes.extend(0x0403_4b50u32.to_le_bytes());
    bytes.extend(20u16.to_le_bytes());
    bytes.extend(&fields);
    bytes.extend(name.as_bytes());
    bytes.extend(&packed);
    let directory_at = bytes.len() as u32;
    let mut directory = Vec::new();
    directory.extend(0x0201_4b50u32.to_le_bytes());
    directory.extend([20, 0, 20, 0]);
    directory.extend(&fields);
    directory.extend([0; 10]);
    directory.extend(0u32.to_le_bytes());
    directory.extend(name.as_bytes());
    bytes.extend(&directory);
    bytes.extend(0x0605_4b50u32.to_le_bytes());
    bytes.extend([0; 4]);
    bytes.extend(1u16.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend((directory.len() as u32).to_le_bytes());
    bytes.extend(directory_at.to_le_bytes());
    bytes.extend(0u16.to_le_bytes());
    bytes
}

#[test]
fn archive_extraction_writes_strictly_aligned_blocks() {
    let large = pattern((BUFFER_SIZE * 4 + 9_876) as u32);
    let (root, inner, state) = card("zip-align", "pack.zip", &deflated_zip("big.bin", &large));
    let recorded = RecordingFs::new(inner);
    extract(&recorded, &state, "/pack.zip", Unpack::default(), Reach::Anywhere);
    assert_eq!(std::fs::read(root.join("pack/big.bin")).unwrap(), large);
    assert_file_aligned(&recorded.writes.lock().unwrap()["/.zip (1).kgb-copy/big.bin"], large.len());

    let (root, inner, state) = card("7z-align", "pack.7z", &seven_zip(&large, 1 << 20));
    let recorded = RecordingFs::new(inner);
    extract(&recorded, &state, "/pack.7z", Unpack::default(), Reach::Anywhere);
    assert_eq!(std::fs::read(root.join("pack/deep/er/big.bin")).unwrap(), large);
    assert_file_aligned(&recorded.writes.lock().unwrap()["/.zip (1).kgb-copy/deep/er/big.bin"], large.len());
}

#[test]
fn an_extraction_looks_once_for_each_folder_above_a_file() {
    let mut zip = pack::Zip::new(0);
    let mut bytes = Vec::new();
    for at in 0..10 {
        bytes.extend(zip.begin(&format!("deep/er/{at}.txt")));
        bytes.extend(b"12345");
        bytes.extend(zip.end(crc32fast::hash(b"12345"), 5));
    }
    bytes.extend(zip.finish());
    let (root, inner, state) = card("zip-looks", "pack.zip", &bytes);
    let recorded = RecordingFs::new(inner);
    extract(&recorded, &state, "/pack.zip", Unpack::default(), Reach::Anywhere);
    assert!(root.join("pack/deep/er/9.txt").exists(), "{}", last(&state));
    let looks = recorded.looks.lock().unwrap();
    for folder in ["/deep", "/deep/er"] {
        assert_eq!(looks.iter().filter(|path| path.ends_with(folder)).count(), 10, "{folder}: {looks:?}");
    }
}
