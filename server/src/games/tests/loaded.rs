//! Queries, windows and marks against an index in memory.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::music::tests::Counting;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};

/// A card overtaken after `stop_after` block reads.
struct StoppingCard {
    inner: HostFs,
    overtaken: Overtaken,
    reads: Arc<AtomicUsize>,
    stop_after: usize,
}

struct CountingFile {
    file: Box<dyn FileRead>,
    overtaken: Overtaken,
    reads: Arc<AtomicUsize>,
    stop_after: usize,
}

impl FileRead for CountingFile {
    fn size(&self) -> u64 {
        self.file.size()
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let got = self.file.read_at(offset, buffer)?;
        if buffer.len() > index::HEAD_BYTES && self.reads.fetch_add(1, Ordering::Relaxed) + 1 >= self.stop_after {
            self.overtaken.raise();
        }
        Ok(got)
    }
}

impl Fs for StoppingCard {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        Ok(Box::new(CountingFile {
            file: self.inner.open(path)?,
            overtaken: self.overtaken.clone(),
            reads: self.reads.clone(),
            stop_after: self.stop_after,
        }))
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
fn a_loaded_index_answers_alike_without_reading_the_card() {
    let fs = Counting::on("loaded-alike");
    std::fs::create_dir_all(on_card(fs.card.root(), crate::card::dirs::APP)).unwrap();
    place(fs.card.root(), fixture::table().as_bytes());
    let catalogue = build(&fs).unwrap();
    let index_bytes = std::fs::metadata(on_card(fs.card.root(), GAMES_INDEX_FILE)).unwrap().len() as usize;
    let loaded = Arc::new(catalogue.load(&fs).unwrap());
    assert_eq!((loaded.catalogue(), loaded.bytes()), (catalogue, index_bytes));

    let console = Console::some();
    let card_marks = console.marks(&fs.card, &catalogue);
    let before = (fs.opens(), fs.reads(), fs.bytes());
    let mem_marks = loaded.marks(&console.installed, &console.listed).unwrap();
    assert_eq!((fs.opens(), fs.reads(), fs.bytes()), before, "marks read nothing from the card");
    assert_eq!(mem_marks, card_marks);

    let texts = ["", "e", "el", "fennick", "fennick w", "fennick", "nothing like it"];
    let mut older_card: Option<Matches> = None;
    let mut older_mem: Option<Matches> = None;
    for text in texts {
        let query = Query { text: text.into(), is_one_per_game: true, ..Query::default() };
        let expected = catalogue.query_from(&fs.card, &query, &card_marks, older_card.as_ref()).unwrap();
        let before = (fs.opens(), fs.reads(), fs.bytes());
        let found = loaded.query_from(&query, &mem_marks, older_mem.as_ref()).unwrap();
        assert_eq!((fs.opens(), fs.reads(), fs.bytes()), before, "query '{text}' reads nothing from card");
        assert_eq!(found, expected, "query '{text}'");

        let expected_window = expected.window(&fs.card, &card_marks, 0, 10).unwrap();
        let opens = fs.opens();
        let reads = fs.reads();
        let got: Vec<Shown> =
            found.read_with(&fs, Some(&loaded), &mem_marks, 0, 10).unwrap().collect::<io::Result<_>>().unwrap();
        assert_eq!(got, expected_window, "window '{text}'");
        let wanted_opens = usize::from(!got.is_empty());
        assert_eq!((fs.opens() - opens, fs.reads() - reads), (wanted_opens, got.len()), "only table lines '{text}'");

        older_card = Some(expected);
        older_mem = Some(found);
    }
}

#[test]
fn a_refused_or_overtaken_load_stops_cleanly_without_corrupting() {
    let fs = Counting::on("loaded-refused");
    std::fs::create_dir_all(on_card(fs.card.root(), crate::card::dirs::APP)).unwrap();
    place(fs.card.root(), fixture::table().as_bytes());
    let catalogue = build(&fs).unwrap();
    let before = (fs.opens(), fs.reads());
    let refused = catalogue.load_within(&fs, 16).unwrap_err();
    assert_eq!(refused.kind(), io::ErrorKind::OutOfMemory);
    assert_eq!((fs.opens(), fs.reads()), before, "over-limit refuses before opening");
    assert_eq!(index::reserve_bytes(usize::MAX).unwrap_err().kind(), io::ErrorKind::OutOfMemory);

    // Multi-chunk index so cancellation happens mid-load.
    let row = |n: usize| {
        format!(
            "{:016X}\tgame\t\t\t15000\tpuzzle\t\ten\tcard\tMade-up Title Number {n}\tOwlfeather\tCTR-P-AAAE\n",
            0x0004_0000_0200_0000_u64 + ((n as u64) << 8)
        )
    };
    let (host, root) = card("loaded-stop");
    let table: String = std::iter::once(format!("{}\n", fixture::HEADER)).chain((0..1_200).map(row)).collect();
    place(&root, table.as_bytes());
    let big = build(&host).unwrap();
    let overtaken = Overtaken::default();
    let reads = Arc::new(AtomicUsize::new(0));
    let card = StoppingCard { inner: host, overtaken: overtaken.clone(), reads: reads.clone(), stop_after: 2 };
    let search_fs = SearchFs::new(Arc::new(card), overtaken);
    let stopped = big.load(&search_fs).unwrap_err();
    assert_eq!(stopped.kind(), io::ErrorKind::Interrupted);
    assert_eq!(reads.load(Ordering::Relaxed), 2, "stopped at its next block");
}

/// Flips one byte on reads past `HEAD_BYTES`.
struct CorruptingCard {
    inner: HostFs,
}

struct CorruptingFile(Box<dyn FileRead>);

impl FileRead for CorruptingFile {
    fn size(&self) -> u64 {
        self.0.size()
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let got = self.0.read_at(offset, buffer)?;
        if offset > 0 && got > 0 {
            buffer[0] ^= 0xFF;
        }
        Ok(got)
    }
}

impl Fs for CorruptingCard {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        let file = self.inner.open(path)?;
        if path == GAMES_INDEX_FILE { Ok(Box::new(CorruptingFile(file))) } else { Ok(file) }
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
fn read_with_rejects_a_changed_table_like_disk_read() {
    let (fs, root, catalogue) = indexed("loaded-stale", fixture::table().as_bytes());
    let loaded = Arc::new(catalogue.load(&fs).unwrap());
    let marks = Console::some().marks(&fs, &catalogue);
    let matches = loaded.query_from(&Query::default(), &marks, None).unwrap();
    let grown = fixture::table() + &fixture::line(400);
    place(&root, grown.as_bytes());
    let disk_err = matches.read(&fs, &marks, 0, 5).err().unwrap();
    let mem_err = matches.read_with(&fs, Some(&loaded), &marks, 0, 5).err().unwrap();
    assert_eq!(crate::failure::Failure::carried(&disk_err), Some(crate::failure::Failure::FileChanged));
    assert_eq!(crate::failure::Failure::carried(&mem_err), Some(crate::failure::Failure::FileChanged));
}

#[test]
fn load_within_reads_header_once_and_catches_mid_load_damage() {
    let fs = Counting::on("loaded-header-once");
    std::fs::create_dir_all(on_card(fs.card.root(), crate::card::dirs::APP)).unwrap();
    place(fs.card.root(), fixture::table().as_bytes());
    let catalogue = build(&fs).unwrap();
    let index_bytes = std::fs::metadata(on_card(fs.card.root(), GAMES_INDEX_FILE)).unwrap().len() as usize;
    let before_bytes = fs.bytes();
    let loaded = catalogue.load(&fs).unwrap();
    assert_eq!(loaded.bytes(), index_bytes);
    assert_eq!(fs.bytes() - before_bytes, index_bytes, "header is not read twice");

    // Pre-raised cancellation stops before allocating or reading.
    let overtaken = Overtaken::default();
    overtaken.raise();
    let search_fs = SearchFs::new(Arc::new(HostFs::new(fs.card.root()).unwrap()), overtaken);
    assert_eq!(catalogue.load(&search_fs).unwrap_err().kind(), io::ErrorKind::Interrupted);

    // Mid-load byte corruption fails CRC validation as FileChanged.
    let corrupt = CorruptingCard { inner: HostFs::new(fs.card.root()).unwrap() };
    let error = catalogue.load(&corrupt).unwrap_err();
    assert_eq!(crate::failure::Failure::carried(&error), Some(crate::failure::Failure::FileChanged));
}
