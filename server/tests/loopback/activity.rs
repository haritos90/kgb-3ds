//! What the network does is listed as a job.

use std::io::{self, Read};
use std::net::Shutdown;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use server::config::{Settings, UndoSpace};
use server::failure::Failure;
use server::host::{HostFs, HostSystem};
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use server::state::{Finished, FinishedInstall, FinishedJob, Job, JobEnd, Kind, Phase, Subject};

use crate::fixture::{Client, Fixture, cia, hung_up, ranged, received, spawn, wait_until};
use crate::waiting::PATIENCE;

/// Each finished job's kind, name, bytes and end.
fn rows(fixture: &Fixture) -> Vec<(Kind, String, u64, JobEnd)> {
    let row = |item: Finished| match item {
        Finished::Job(ended) => {
            let name =
                ended.job.path().map_or_else(|| ended.job.title(lang::Language::DEFAULT.locale()), str::to_string);
            Some((ended.job.kind, name, ended.done, ended.end))
        }
        Finished::Install(_) => None,
    };
    fixture.state.finished().into_iter().filter_map(row).collect()
}

#[test]
fn a_download_leaves_one_row_however_many_ranges_it_took() {
    let fixture = Fixture::new();
    assert_eq!(fixture.call("PUT", "/clip.mp4", &[], b"0123456789").status, 201);
    let before = rows(&fixture).len();
    assert_eq!(fixture.call("GET", "/clip.mp4", &[("Range", "bytes=0-3")], b"").status, 206);
    assert_eq!(fixture.call("GET", "/clip.mp4", &[("Range", "bytes=4-")], b"").status, 206);
    wait_until(|| rows(&fixture).len() > before && fixture.state.transfers().is_empty());
    let read = (Kind::Download, "/clip.mp4".to_string(), 10, JobEnd::Done);
    assert_eq!(rows(&fixture)[before..], [read]);
    let saved = fixture.call("GET", "/clip.mp4?dl=1", &[], b"");
    assert_eq!(saved.text(), "0123456789");
    wait_until(|| rows(&fixture).last().is_some_and(|row| row.2 == 20));
    let recent = fixture.call("GET", "/:api/recent", &[], b"");
    assert!(recent.text().contains(r#""kind":"download","name":"/clip.mp4""#), "{}", recent.text());
}

#[test]
fn every_change_over_the_network_leaves_a_row_with_nothing_to_undo() {
    let no_undo = Settings { undo_space: UndoSpace::OFF, is_pin_enabled: false, ..Settings::default() };
    let fixture = Fixture::configured(&no_undo, HostSystem::default(), None);
    let asks = [
        ("PUT", "/a.txt", &[][..], &b"abc"[..], 201),
        ("PUT", "/a.txt", &[], b"abcd", 204),
        ("MKCOL", "/box", &[], b"", 201),
        ("COPY", "/a.txt", &[("Destination", "/box/a.txt")], b"", 201),
        ("MOVE", "/box/a.txt", &[("Destination", "/box/b.txt")], b"", 201),
        ("MOVE", "/box/b.txt", &[("Destination", "/b.txt")], b"", 201),
        ("DELETE", "/b.txt", &[], b"", 204),
    ];
    for (method, path, headers, body, status) in asks {
        assert_eq!(fixture.call(method, path, headers, body).status, status, "{method} {path}");
    }
    let kinds: Vec<(Kind, JobEnd)> = rows(&fixture).into_iter().map(|row| (row.0, row.3)).collect();
    let made = [Kind::Upload, Kind::Replace, Kind::NewFolder, Kind::Copy, Kind::Rename, Kind::Move, Kind::Delete];
    assert_eq!(kinds, made.map(|kind| (kind, JobEnd::Done)));
    assert!(fixture.call("GET", "/:api/recent", &[], b"").text().contains(r#""own":true"#));
    // A body cut short is listed as failed.
    let mut client = fixture.connect();
    client.send(b"PUT /d.txt HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\n\r\nabc");
    client.input.get_ref().0.shutdown(Shutdown::Write).unwrap();
    let _ = client.input.read_to_end(&mut Vec::new());
    wait_until(|| rows(&fixture).len() > made.len());
    let last = rows(&fixture).pop().unwrap();
    assert!(last.0 == Kind::Upload && matches!(last.3, JobEnd::Failed(_)), "{last:?}");
    // One refused before its body is too.
    assert_eq!(fixture.call("PUT", "/none/e.txt", &[], b"x").status, 409);
    let refused = rows(&fixture).pop().unwrap();
    assert!(refused.0 == Kind::Upload && refused.1 == "/none/e.txt" && matches!(refused.3, JobEnd::Failed(_)));
}

#[test]
fn a_paused_upload_keeps_its_row_until_its_resume_ends_it() {
    let fixture = Fixture::new();
    let all = vec![b'x'; 256 * 1024];
    hung_up(&fixture, "/big.bin", &all, 0, 4096);
    wait_until(|| fixture.state.transfers().iter().any(|transfer| transfer.phase() == Phase::Waiting));
    assert!(rows(&fixture).is_empty());
    let held = received(&fixture, "/big.bin") as usize;
    assert_eq!(ranged(&fixture, "/big.bin", &all, held, all.len()).status, 201);
    wait_until(|| fixture.state.transfers().is_empty());
    assert_eq!(rows(&fixture), [(Kind::Upload, "/big.bin".to_string(), all.len() as u64, JobEnd::Done)]);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_placed_homebrew_stays_an_install_until_the_card_is_read_again() {
    let fixture = Fixture::new();
    fixture.state.serve_card_reads();
    let state = fixture.state.clone();
    let reader = std::thread::spawn(move || {
        wait_until(|| state.card_read_asked().is_some());
        let installing = state.transfers().iter().any(|transfer| transfer.job().kind == Kind::Install);
        state.card_read_done(state.card_read_asked().unwrap_or_default());
        installing
    });
    assert_eq!(fixture.call("PUT", "/:api/install/tool.3dsx", &[], b"3DSX").status, 201);
    assert!(reader.join().unwrap(), "the install left the list before the reading");
    let finished = fixture.state.finished();
    assert!(matches!(finished.as_slice(), [Finished::Install(install)] if install.is_ok()), "{finished:?}");
    // The page reads the console's own words for it.
    let recent = fixture.call("GET", "/:api/recent", &[], b"").text().to_string();
    assert!(recent.contains(r#""job":"install","text":"Installed tool.3dsx""#), "{recent}");
}

#[test]
fn the_page_reads_a_warning_row_and_the_same_rows_after_a_restart() {
    let before = Fixture::new();
    assert_eq!(before.call("PUT", "/a.txt", &[], b"abc").status, 201);
    let stale = FinishedInstall {
        warning: Some(Failure::ListStale.into()),
        ..FinishedInstall::new("Stale.cia", 900, Duration::ZERO, None)
    };
    before.state.finish_install(stale);
    let removal = Job::new(Kind::Uninstall, Subject::Title("Emerald".into()));
    let warned = FinishedJob {
        job: removal,
        done: 512,
        total: 512,
        counts_items: false,
        found: 0,
        skipped: 0,
        end: JobEnd::Warned(Failure::ListStale.into()),
        took: Duration::ZERO,
        undo: None,
        peer: None,
        ended_at: Some(1_795_702_591),
        seq: 0,
        moved: Vec::new(),
        deleted: Vec::new(),
    };
    let dropped = FinishedJob { end: JobEnd::Dropped(Failure::NandOff.into()), ..warned.clone() };
    before.state.finish_job(warned);
    before.state.finish_job(dropped);
    let page = before.call("GET", "/:api/recent", &[], b"").text().to_string();
    assert_eq!(page.matches(r#""state":"warning""#).count(), 2, "{page}");
    assert!(page.contains(r#""state":"warning","ended_at":1795702591}"#), "{page}");
    assert!(page.contains(r#""ok":true,"message":"List may be out of date","code":"list_stale""#), "{page}");
    assert!(page.contains(r#""name":"Stale.cia""#) && page.contains(r#""state":"done""#), "{page}");
    let words = r#""ok":false,"message":"NAND access off","code":"nand_off""#;
    assert!(page.contains(words) && page.contains(r#""state":"cancelled""#), "{page}");
    // The next run reads what this one kept.
    assert!(before.state.save_finished(&HostFs::new(&before.root).unwrap(), true).unwrap());
    let after = Fixture::new();
    assert_eq!(after.call("GET", "/:api/recent", &[], b"").text(), "[]");
    after.state.restore_finished(&HostFs::new(&before.root).unwrap(), false);
    assert_eq!(after.call("GET", "/:api/recent", &[], b"").text(), page);
}

#[test]
fn a_legacy_timeless_row_reports_null_ended_at_on_recent() {
    let fixture = Fixture::new();
    let legacy = FinishedInstall { ended_at: None, ..FinishedInstall::new("Legacy.cia", 512, Duration::ZERO, None) };
    let timed = FinishedInstall {
        ended_at: Some(1_795_702_591),
        ..FinishedInstall::new("Fresh.cia", 1024, Duration::ZERO, None)
    };
    fixture.state.finish_install(legacy);
    fixture.state.finish_install(timed);
    let page = fixture.call("GET", "/:api/recent", &[], b"").text().to_string();
    assert!(page.contains(r#""name":"Legacy.cia""#) && page.contains(r#""state":"done","ended_at":null}"#), "{page}");
    assert!(
        page.contains(r#""name":"Fresh.cia""#) && page.contains(r#""state":"done","ended_at":1795702591}"#),
        "{page}"
    );
}

/// Holds file reads while shut, to inspect mid-checksum state.
struct ReadGate {
    is_shut: AtomicBool,
    reached: AtomicUsize,
}

impl ReadGate {
    const fn new() -> ReadGate {
        ReadGate { is_shut: AtomicBool::new(false), reached: AtomicUsize::new(0) }
    }

    fn pass(&self) {
        if self.is_shut.load(Ordering::Acquire) {
            self.reached.fetch_add(1, Ordering::AcqRel);
            wait_until(|| !self.is_shut.load(Ordering::Acquire));
        }
    }

    fn shut(&self) -> ShutRead<'_> {
        self.reached.store(0, Ordering::Release);
        self.is_shut.store(true, Ordering::Release);
        ShutRead(self)
    }
}

struct ShutRead<'a>(&'a ReadGate);

impl Drop for ShutRead<'_> {
    fn drop(&mut self) {
        self.0.is_shut.store(false, Ordering::Release);
    }
}

struct GatedRead {
    file: Box<dyn FileRead>,
    gate: &'static ReadGate,
}

impl FileRead for GatedRead {
    fn size(&self) -> u64 {
        self.file.size()
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        self.gate.pass();
        self.file.read_at(offset, buffer)
    }
}

struct GatedReads {
    card: HostFs,
    gate: &'static ReadGate,
}

impl Fs for GatedReads {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.card.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.card.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        Ok(Box::new(GatedRead { file: self.card.open(path)?, gate: self.gate }))
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.card.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.card.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.card.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.card.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.card.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.card.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.card.space()
    }
}

static HASH_GATE: ReadGate = ReadGate::new();
static STOP_GATE: ReadGate = ReadGate::new();

#[test]
fn a_checksum_stays_out_of_activity_and_history_while_changes_stay() {
    let settings = Settings { is_pin_enabled: false, ..Settings::default() };
    let fixture =
        Fixture::over(&settings, HostSystem::default(), None, |card| Arc::new(GatedReads { card, gate: &HASH_GATE }));
    assert_eq!(fixture.call("PUT", "/notes.txt", &[], b"hello world").status, 201);
    assert_eq!(fixture.call("PUT", "/:api/install/game.cia", &[], &cia(0x0004000000055D00, 1000)).status, 201);
    wait_until(|| fixture.state.transfers().is_empty() && fixture.state.finished().len() == 2);
    let before = fixture.state.finished();

    let shut = HASH_GATE.shut();
    let port = fixture.server.port();
    let (send, receive) = mpsc::channel();
    spawn(move || send.send(Client::new(port).request("GET", "/:api/hash?path=/notes.txt", &[], b"")).unwrap());
    wait_until(|| HASH_GATE.reached.load(Ordering::Acquire) > 0);
    assert!(fixture.state.transfers().is_empty(), "checksum must not be listed while running");
    assert_eq!((fixture.state.transfer_count(), fixture.state.work_count()), (0, 0));
    assert_eq!(fixture.call("GET", "/:api/transfers", &[], b"").text(), "[]");
    drop(shut);

    let answer = receive.recv_timeout(PATIENCE).unwrap();
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert!(answer.text().contains("\"crc32\":\"0d4a1185\""), "{}", answer.text());
    assert!(answer.text().contains("b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"));
    assert_eq!(fixture.state.finished(), before, "checksum must leave no finished row");
    let recent = fixture.call("GET", "/:api/recent", &[], b"").text().to_string();
    assert!(recent.contains(r#""kind":"upload","name":"/notes.txt""#), "{recent}");
    assert!(recent.contains(r#""kind":"install","name":"game.cia""#), "{recent}");
    assert!(!recent.contains(r#""kind":"hash""#), "{recent}");
}

#[test]
fn closing_cancels_a_running_checksum_without_listing_it() {
    let settings = Settings { is_pin_enabled: false, ..Settings::default() };
    let fixture =
        Fixture::over(&settings, HostSystem::default(), None, |card| Arc::new(GatedReads { card, gate: &STOP_GATE }));
    std::fs::write(fixture.root.join("big.bin"), vec![0x5a; 256 << 10]).unwrap();
    let shut = STOP_GATE.shut();
    let port = fixture.server.port();
    let (send, receive) = mpsc::channel();
    spawn(move || send.send(Client::new(port).request("GET", "/:api/hash?path=/big.bin", &[], b"")).unwrap());
    wait_until(|| STOP_GATE.reached.load(Ordering::Acquire) > 0);
    assert_eq!(fixture.call("GET", "/:api/transfers", &[], b"").text(), "[]");
    fixture.state.begin_closing();
    drop(shut);

    let answer = receive.recv_timeout(PATIENCE).unwrap();
    assert_eq!(answer.status, 409, "{}", answer.text());
    assert!(answer.text().contains(r#""code":"cancelled""#), "{}", answer.text());
    assert!(fixture.state.transfers().is_empty() && fixture.state.finished().is_empty());
    assert_eq!(fixture.call("GET", "/:api/recent", &[], b"").text(), "[]");
}
