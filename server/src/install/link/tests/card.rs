//! Cards that list, fill or flush oddly.

use std::io;
use std::path::Path;

use super::resume::{BIG, FIRST_CUT, TAG, asked_from, downloads, kept, large_cia, link, served};
use super::*;
use crate::install::link::fetch::MOST_IDLE_TRIES;
use crate::install::link::part::{self, SAFE_BLOCK_BYTES};
use crate::install::link::proof::Validator;
use crate::install::link::record::{Landing, Record};
use crate::platform::{Entry, FileRead, FileWrite, Fs};

/// A card that misbehaves as a test asks.
struct Odd {
    inner: HostFs,
    root: PathBuf,
    /// Free room is this less the files on the card.
    capacity: Option<u64>,
    /// Lists every record before any part.
    records_first: bool,
    /// Refuses to cut a part below what its record names.
    strict: bool,
}

impl Odd {
    fn new(name: &str) -> Odd {
        let root =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/install-unit").join(format!("card-{name}"));
        std::fs::remove_dir_all(&root).ok();
        let inner = HostFs::new(&root).unwrap();
        crate::card::ensure_dirs(&inner, dirs::DOWNLOADS).unwrap();
        Odd { inner, root, capacity: None, records_first: false, strict: false }
    }
}

fn is_named(name: &str, ending: &str) -> bool {
    Path::new(name).extension().is_some_and(|extension| extension == ending)
}

fn used(path: &Path) -> u64 {
    let each = |entry: std::fs::DirEntry| match entry.metadata() {
        Ok(meta) if meta.is_dir() => used(&entry.path()),
        Ok(meta) => meta.len(),
        Err(_) => 0,
    };
    std::fs::read_dir(path).map_or(0, |list| list.filter_map(std::result::Result::ok).map(each).sum())
}

impl Fs for Odd {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        if !self.records_first {
            return self.inner.list(path, each);
        }
        let mut entries = Vec::new();
        self.inner.list(path, &mut |entry| {
            entries.push(entry);
            true
        })?;
        entries.sort_by_key(|entry| (!is_named(&entry.name, "info"), entry.name.clone()));
        for entry in entries {
            if !each(entry) {
                break;
            }
        }
        Ok(())
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        if let Some(capacity) = self.capacity {
            let existing = self.inner.stat(path).map_or(0, |entry| entry.size);
            let available = capacity.saturating_sub(used(&self.root)).saturating_add(existing);
            if size.unwrap_or(1) > available {
                return Err(io::ErrorKind::StorageFull.into());
            }
        }
        self.inner.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        if let Some(capacity) = self.capacity {
            let existing = self.inner.stat(path).map_or(0, |entry| entry.size);
            let free = capacity.saturating_sub(used(&self.root));
            if size.is_some_and(|end| end > existing && end - existing > free) {
                return Err(io::ErrorKind::StorageFull.into());
            }
        }
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn shrink(&self, path: &str, size: u64) -> io::Result<()> {
        let id = crate::paths::name(path).trim_end_matches(".data").to_string();
        if self.strict && part::read_record(self, &id).is_some_and(|record| record.flushed > size) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        self.inner.shrink(path, size)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        match self.capacity {
            Some(capacity) => Ok(Space { free: capacity.saturating_sub(used(&self.root)), total: capacity }),
            None => self.inner.space(),
        }
    }
}

fn rig_on(card: Odd) -> Rig {
    let root = card.root.clone();
    let mut system = HostSystem::default();
    system.info.ip = OWN.into();
    let system = Arc::new(system);
    let state = State::new(Settings::default());
    let fs: Arc<dyn Fs> = Arc::new(card);
    let installer = Installer::start(system.clone(), fs.clone(), state.clone()).unwrap();
    installer.set_reconnect_pause(Duration::from_millis(1));
    Rig { installer, system, state, root, fs }
}

fn record(shown: &str, flushed: u64, length: u64) -> Record {
    let validator = Some(Validator::Tag("\"v1\"".into()));
    Record {
        link: shown.into(),
        landing: Landing::Install,
        length,
        validator,
        flushed,
        hop: Some([3; 32]),
        is_whole_link: true,
    }
}

/// Part of `size` bytes beside its record.
fn planted(fs: &dyn Fs, shown: &str, size: u64, flushed: u64, length: u64) -> String {
    let id = part::id_of(shown);
    let mut file = fs.create(&part::data_path(&id), None).unwrap();
    file.write(&vec![5; usize::try_from(size).unwrap()]).unwrap();
    file.finish().unwrap();
    part::write_record(fs, &id, &record(shown, flushed, length)).unwrap();
    id
}

fn files(card: &Odd) -> Vec<String> {
    let folder = card.root.join(dirs::DOWNLOADS.trim_start_matches('/'));
    let mut names: Vec<String> =
        std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn more_room_never_turns_an_install_into_a_failure() {
    let file = large_cia(BIG, 0);
    let whole = file.len() as u64;
    // Kept links sit on the card during room check.
    let (need, links) = (start::room_first(whole, whole, None), (link("app.cia").len() + 1) as u64);
    let dropping = [vec![FIRST_CUT], vec![0; MOST_IDLE_TRIES as usize]].concat();
    for (name, free, parts) in [("under", need - 1, 0), ("at", need, 2), ("over", need + 1, 2)] {
        let mut card = Odd::new(&format!("edge-{name}-drop"));
        card.capacity = Some(free + links);
        let rig = rig_on(card);
        rig.serve(&link("app.cia"), served(&file, &[TAG], &dropping));
        rig.send(&link("app.cia"));
        assert_eq!(downloads(&rig).len(), parts, "{name}: the way taken");
        let mut card = Odd::new(&format!("edge-{name}"));
        card.capacity = Some(free + links);
        let rig = rig_on(card);
        rig.serve(&link("app.cia"), served(&file, &[TAG], &[]));
        rig.send(&link("app.cia"));
        assert_eq!(rig.failure("app.cia"), None, "{name}");
    }
}

#[test]
fn a_whole_part_refused_for_room_stays_recorded_then_installs_without_the_site() {
    let file = large_cia(BIG, 0);
    let whole = file.len() as u64;
    let mut card = Odd::new("whole");
    card.capacity = Some(start::room_first(whole, whole, None) + (1 << 20));
    let rig = rig_on(card);
    let go = Arc::new(AtomicBool::new(false));
    // No validator: the part could not go on, only land.
    rig.serve(&link("app.cia"), Site::Paused { bytes: file.clone(), at: 1 << 20, go: go.clone() });
    rig.installer.install_links(&link("app.cia")).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while downloads(&rig).is_empty() {
        assert!(Instant::now() < deadline, "no part began");
        std::thread::sleep(Duration::from_millis(5));
    }
    // The card fills while it downloads.
    let filler = rig.root.join("filler.bin");
    std::fs::write(&filler, vec![0; 8 << 20]).unwrap();
    go.store(true, Ordering::Release);
    rig.settle();
    assert_eq!(rig.failure("app.cia"), Some(Failure::SdFull));
    let listed = rig.state.unfinished();
    assert_eq!((listed.len(), listed[0].held, listed[0].total), (1, whole, whole), "listed whole");
    std::fs::remove_file(filler).unwrap();
    asked_from(&rig);
    rig.installer.resume_download(&listed[0].id).unwrap();
    rig.settle();
    assert_eq!(*rig.system.installed.lock().unwrap(), file);
    assert_eq!(asked_from(&rig), [], "nothing asked of the site");
    assert_eq!(downloads(&rig), Vec::<String>::new());
}

#[test]
fn a_kept_part_that_no_longer_fits_is_refused_before_its_rest_and_stays() {
    let file = large_cia(BIG, 0);
    let whole = file.len() as u64;
    let mut card = Odd::new("full");
    card.capacity = Some(start::room_first(whole, whole, None) + (1 << 20));
    let rig = rig_on(card);
    kept(&rig, &link("app.cia"), &file, &[TAG]);
    std::fs::write(rig.root.join("filler.bin"), vec![0; 8 << 20]).unwrap();
    rig.serve(&link("app.cia"), served(&file, &[TAG], &[]));
    rig.send(&link("app.cia"));
    assert_eq!(rig.failure("app.cia"), Some(Failure::SdFull));
    assert_eq!(asked_from(&rig), []);
    assert_eq!(downloads(&rig).len(), 2);
}

#[test]
fn start_lists_the_whole_folder_and_never_deletes_a_sound_part_past_the_rows() {
    let mut card = Odd::new("many");
    card.records_first = true;
    let parts = 65;
    for n in 0..parts {
        planted(&card, &link(&format!("{n}.cia")), 2 * SAFE_BLOCK_BYTES, 2 * SAFE_BLOCK_BYTES, 8 * SAFE_BLOCK_BYTES);
    }
    let state = State::new(Settings::default());
    read_unfinished(&card, &state);
    assert_eq!(files(&card).iter().filter(|name| is_named(name, "data")).count(), parts);
    assert_eq!(state.unfinished().len(), 64, "the rows are capped");
    std::fs::remove_dir_all(&card.root).ok();
}

#[test]
fn a_part_shorter_than_its_record_or_with_nothing_usable_goes() {
    let card = Odd::new("useless");
    planted(&card, &link("short.cia"), SAFE_BLOCK_BYTES, 2 * SAFE_BLOCK_BYTES, 8 * SAFE_BLOCK_BYTES);
    planted(&card, &link("empty.cia"), 100, 100, 8 * SAFE_BLOCK_BYTES);
    assert_eq!(part::read_all(&card, 4).len(), 0);
    assert_eq!(files(&card), Vec::<String>::new());
    std::fs::remove_dir_all(&card.root).ok();
}

#[test]
fn start_reads_no_more_than_its_most_in_the_order_rows_keep() {
    let card = Odd::new("order");
    for n in 0..3 {
        planted(&card, &link(&format!("{n}.cia")), 2 * SAFE_BLOCK_BYTES, 2 * SAFE_BLOCK_BYTES, 8 * SAFE_BLOCK_BYTES);
    }
    assert!(part::read_all(&card, 1).len() <= 1);
    let read: Vec<String> = part::read_all(&card, 4).into_iter().map(|(id, ..)| id).collect();
    let state = State::new(Settings::default());
    read_unfinished(&card, &state);
    let rows: Vec<String> = state.unfinished().into_iter().map(|kept| kept.id).collect();
    assert_eq!(rows, read);
    std::fs::remove_dir_all(&card.root).ok();
}

#[test]
fn a_file_not_named_by_an_id_is_left_alone() {
    let card = Odd::new("not-ours");
    let path = crate::paths::join(dirs::DOWNLOADS, &format!("{}.info", "z".repeat(32)));
    crate::card::write_whole(&card, &path, b"mine").unwrap();
    part::read_all(&card, 4);
    assert!(crate::card::metadata(&card, &path).unwrap().is_some());
    std::fs::remove_dir_all(&card.root).ok();
}

#[test]
fn a_record_is_cut_before_its_part() {
    let mut card = Odd::new("cut");
    card.strict = true;
    let shown = link("app.cia");
    let id = planted(&card, &shown, 3 * SAFE_BLOCK_BYTES + 77, 2 * SAFE_BLOCK_BYTES + 5, 8 * SAFE_BLOCK_BYTES);
    assert_eq!(part::take_up(&card, &id, &shown).unwrap().map(|kept| kept.safe), Some(2 * SAFE_BLOCK_BYTES));
    std::fs::remove_dir_all(&card.root).ok();
    // Cutting on a full card propagates the error without deleting.
    let mut card = Odd::new("cut-full");
    let id = planted(&card, &shown, 3 * SAFE_BLOCK_BYTES + 77, 2 * SAFE_BLOCK_BYTES + 5, 8 * SAFE_BLOCK_BYTES);
    card.capacity = Some(used(&card.root));
    assert_eq!(part::take_up(&card, &id, &shown).err().map(|error| error.kind()), Some(io::ErrorKind::StorageFull));
    assert_eq!(files(&card), [format!("{id}.data"), format!("{id}.info")]);
    std::fs::remove_dir_all(&card.root).ok();
    // Already aligned: full card succeeds without touching disk.
    let mut card = Odd::new("cut-aligned");
    let id = planted(&card, &shown, 2 * SAFE_BLOCK_BYTES, 2 * SAFE_BLOCK_BYTES, 8 * SAFE_BLOCK_BYTES);
    card.capacity = Some(used(&card.root));
    assert_eq!(part::take_up(&card, &id, &shown).unwrap().map(|kept| kept.safe), Some(2 * SAFE_BLOCK_BYTES));
    std::fs::remove_dir_all(&card.root).ok();
}

/// A file whose flush always fails.
struct Unflushed(Box<dyn FileWrite>);

impl FileWrite for Unflushed {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        self.0.write(buffer)
    }
    fn sync(&mut self) -> io::Result<()> {
        Err(io::ErrorKind::Other.into())
    }
    fn finish(self: Box<Self>) -> io::Result<()> {
        self.0.finish()
    }
}

/// A part's writer over `file`, its record at zero.
fn checkpointed(card: &Arc<dyn Fs>, file: Box<dyn FileWrite>, tally: &Arc<part::Tally>) -> part::Checkpointed {
    let id = part::id_of(&link("app.cia"));
    let record = record(&link("app.cia"), 0, 4 * part::CHECKPOINT_BYTES);
    part::write_record(card.as_ref(), &id, &record).unwrap();
    part::Checkpointed { file, fs: card.clone(), id, record: Some(record), tally: tally.clone(), since: 0 }
}

#[test]
fn a_failed_flush_fails_the_write_and_never_advances_the_record() {
    let card = Odd::new("unflushed");
    let root = card.root.clone();
    let card: Arc<dyn Fs> = Arc::new(card);
    let id = part::id_of(&link("app.cia"));
    let file = Box::new(Unflushed(card.create(&part::data_path(&id), None).unwrap()));
    let tally = part::Tally::starting_at(0);
    let mut writer = checkpointed(&card, file, &tally);
    let wrote = writer.write(&vec![1; usize::try_from(part::CHECKPOINT_BYTES).unwrap()]);
    let flushed = part::read_record(card.as_ref(), &id).map(|record| record.flushed);
    drop(writer);
    std::fs::remove_dir_all(root).ok();
    assert!(wrote.is_err() && tally.has_broken(), "the failed flush is the write's failure");
    assert_eq!(flushed, Some(0), "the record names no byte not flushed");
}

#[test]
fn a_checkpoint_falls_on_its_last_byte_and_a_failed_write_is_never_held() {
    let card = Odd::new("checkpoint");
    let root = card.root.clone();
    let card: Arc<dyn Fs> = Arc::new(card);
    let id = part::id_of(&link("app.cia"));
    let file = card.create(&part::data_path(&id), None).unwrap();
    let tally = part::Tally::starting_at(0);
    let mut writer = checkpointed(&card, file, &tally);
    writer.write(&vec![1; usize::try_from(part::CHECKPOINT_BYTES).unwrap()]).unwrap();
    let flushed = part::read_record(card.as_ref(), &id).map(|record| record.flushed);
    drop(writer);
    std::fs::remove_dir_all(root).ok();
    assert_eq!(flushed, Some(part::CHECKPOINT_BYTES));
    let tally = part::Tally::starting_at(7);
    assert!(tally.count(5, Err::<(), io::Error>(io::ErrorKind::Other.into())).is_err());
    assert_eq!((tally.held(), tally.has_broken()), (7, true));
}

#[test]
fn deleting_an_unlisted_download_removes_nothing() {
    let card = Odd::new("unlisted");
    let id = planted(&card, &link("app.cia"), 2 * SAFE_BLOCK_BYTES, 2 * SAFE_BLOCK_BYTES, 8 * SAFE_BLOCK_BYTES);
    let rig = rig_on(card);
    assert!(!rig.installer.delete_download(&id));
    assert_eq!(downloads(&rig).len(), 2);
}

#[test]
fn a_cia_below_one_checkpoint_streams_without_a_part() {
    let head = crate::cia::Header::parse(&promising(0)).unwrap().total();
    let under = large_cia(part::CHECKPOINT_BYTES - head - 64, 0);
    let at = large_cia(part::CHECKPOINT_BYTES - head, 0);
    assert_eq!((under.len() as u64, at.len() as u64), (part::CHECKPOINT_BYTES - 64, part::CHECKPOINT_BYTES));
    let dropping = [vec![FIRST_CUT], vec![0; MOST_IDLE_TRIES as usize]].concat();
    for (name, file, parts) in [("under", &under, 0), ("at", &at, 2)] {
        let rig = rig_on(Odd::new(&format!("ckpt-{name}")));
        rig.serve(&link("app.cia"), served(file, &[TAG], &dropping));
        rig.send(&link("app.cia"));
        assert_eq!(downloads(&rig).len(), parts, "{name}");
    }
}

/// Fills `root` up to `capacity` so zero free bytes remain.
fn fill_to_zero(root: &Path, capacity: u64) {
    let free = capacity.saturating_sub(used(root));
    std::fs::write(root.join("filler.bin"), vec![0; usize::try_from(free).unwrap()]).unwrap();
}

#[test]
fn resuming_partial_or_whole_part_on_a_zero_free_card_keeps_both() {
    let file = large_cia(BIG, 0);
    let whole = file.len() as u64;
    let cap = start::room_first(whole, whole, None) + (1 << 20);
    let url = link("app.cia");
    let id = part::id_of(&url);
    // Partial kept part with zero free bytes left.
    let mut card = Odd::new("zero-partial");
    card.capacity = Some(cap);
    let rig = rig_on(card);
    kept(&rig, &url, &file, &[TAG]);
    fill_to_zero(&rig.root, cap);
    let data_before = std::fs::read(rig.root.join(part::data_path(&id).trim_start_matches('/'))).unwrap();
    let info_before = std::fs::read(rig.root.join(part::record_path(&id).trim_start_matches('/'))).unwrap();
    rig.serve(&url, served(&file, &[TAG], &[]));
    rig.installer.resume_download(&id).unwrap();
    rig.settle();
    assert_eq!(rig.failure("app.cia"), Some(Failure::SdFull));
    assert_eq!(asked_from(&rig), []);
    assert_eq!(std::fs::read(rig.root.join(part::data_path(&id).trim_start_matches('/'))).unwrap(), data_before);
    assert_eq!(std::fs::read(rig.root.join(part::record_path(&id).trim_start_matches('/'))).unwrap(), info_before);
    assert_eq!(rig.state.unfinished().len(), 1);
    // Finished whole kept part with zero free bytes left.
    let mut card = Odd::new("zero-whole");
    card.capacity = Some(cap);
    let mut writer = card.inner.create(&part::data_path(&id), None).unwrap();
    writer.write(&file).unwrap();
    writer.finish().unwrap();
    let whole_rec = Record { validator: None, ..record(&url, whole, whole) };
    part::write_record(&card.inner, &id, &whole_rec).unwrap();
    fill_to_zero(&card.root, cap);
    let rig = rig_on(card);
    read_unfinished(rig.installer.fs.as_ref(), &rig.state);
    let data_before = std::fs::read(rig.root.join(part::data_path(&id).trim_start_matches('/'))).unwrap();
    let info_before = std::fs::read(rig.root.join(part::record_path(&id).trim_start_matches('/'))).unwrap();
    rig.serve(&url, served(&file, &[TAG], &[]));
    rig.installer.resume_download(&id).unwrap();
    rig.settle();
    assert_eq!(rig.failure("app.cia"), Some(Failure::SdFull));
    assert_eq!(asked_from(&rig), []);
    assert_eq!(std::fs::read(rig.root.join(part::data_path(&id).trim_start_matches('/'))).unwrap(), data_before);
    assert_eq!(std::fs::read(rig.root.join(part::record_path(&id).trim_start_matches('/'))).unwrap(), info_before);
    assert_eq!(rig.state.unfinished().len(), 1);
}

#[test]
fn a_whole_unvalidated_part_whose_record_cannot_save_leaves_no_orphan() {
    let file = large_cia(BIG, 0);
    let whole = file.len() as u64;
    let cap = start::room_first(whole, whole, None) + (1 << 20);
    let mut card = Odd::new("orphan-full");
    card.capacity = Some(cap);
    let rig = rig_on(card);
    let go = Arc::new(AtomicBool::new(false));
    let url = link("app.cia");
    rig.serve(&url, Site::Paused { bytes: file, at: 1 << 20, go: go.clone() });
    rig.installer.install_links(&url).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while downloads(&rig).is_empty() {
        assert!(Instant::now() < deadline, "no part began");
        std::thread::sleep(Duration::from_millis(5));
    }
    fill_to_zero(&rig.root, cap);
    go.store(true, Ordering::Release);
    rig.settle();
    assert_eq!(rig.failure("app.cia"), Some(Failure::SdFull));
    assert_eq!(downloads(&rig), Vec::<String>::new(), "no unlisted data orphan");
    assert_eq!(rig.state.unfinished(), []);
}
