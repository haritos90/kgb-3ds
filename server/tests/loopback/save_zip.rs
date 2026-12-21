//! A game's backups listed, and one downloaded as a ZIP.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use server::card::dirs;
use server::config::Settings;
use server::failure::Failure;
use server::host::{HostFs, HostSystem};
use server::platform::{Entry, FileRead, FileWrite, Fs, Media, Space, Title};
use server::state::{Finished, JobEnd, Kind};
use server::time::{self, DateFormat, TimeFormat};

use crate::fixture::{Client, Fixture, Response, wait_until};

const GAME: u64 = 0x0004_0000_0012_6300;
const NAME: &str = "Skyglider Resort";

/// A console whose one game keeps `files` as its save.
fn console(test: &str, files: &[(&str, &[u8])]) -> HostSystem {
    let saves = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/loopback-save-zip").join(test);
    let _ = fs::remove_dir_all(&saves);
    let save = saves.join("0004000000126300");
    for (name, bytes) in files {
        fs::create_dir_all(save.join(name).parent().unwrap()).unwrap();
        fs::write(save.join(name), bytes).unwrap();
    }
    let mut system = HostSystem::default();
    system.saves = Some(saves);
    system.add_title(Title { id: GAME, media: Some(Media::Sd), name: NAME.into(), ..Title::default() });
    system
}

fn quiet() -> Settings {
    Settings { is_pin_enabled: false, ..Settings::default() }
}

/// A fixture whose game keeps `files`, one backup made.
fn made(test: &str, files: &[(&str, &[u8])]) -> Fixture {
    let fixture = Fixture::configured(&quiet(), console(test, files), None);
    assert_eq!(fixture.call("POST", "/:api/backup?id=0004000000126300", &[], b"").status, 204);
    fixture
}

fn list(fixture: &Fixture) -> Response {
    fixture.call("GET", "/:api/backups?id=0004000000126300", &[], b"")
}

/// The stamps a list names, newest first.
fn stamps(list: &Response) -> Vec<String> {
    let found = list.text().split("\"stamp\":\"").skip(1);
    found.map(|rest| rest.split('"').next().unwrap().to_string()).collect()
}

fn zip_path(stamp: &str) -> String {
    format!("/:api/backups/zip?id=0004000000126300&stamp={stamp}")
}

/// Where the backup `stamp` lies on the host.
fn on_host(fixture: &Fixture, stamp: &str) -> PathBuf {
    fixture.root.join(dirs::SAVES.trim_start_matches('/')).join(format!("3ds/0004000000126300 {NAME}")).join(stamp)
}

/// Each finished job's kind, path, bytes and end.
fn rows(fixture: &Fixture) -> Vec<(Kind, String, u64, JobEnd)> {
    let row = |item: Finished| match item {
        Finished::Job(ended) => {
            Some((ended.job.kind, ended.job.path().unwrap_or_default().to_string(), ended.done, ended.end))
        }
        Finished::Install(_) => None,
    };
    fixture.state.finished().into_iter().filter_map(row).collect()
}

/// An old backup, made before ID folders, two files.
fn old_backup(fixture: &Fixture) {
    let version = fixture.root.join(dirs::SAVES.trim_start_matches('/')).join(NAME).join("20200101-000000");
    fs::create_dir_all(version.join("slot")).unwrap();
    fs::write(version.join("main.sav"), b"old").unwrap();
    fs::write(version.join("slot/2.sav"), b"older").unwrap();
}

/// The files of a ZIP, with checksums checked.
fn unzip(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let short = |at: usize| usize::from(u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap()));
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let end = bytes.len() - 22;
    assert_eq!(word(end), 0x0605_4b50);
    let mut at = word(end + 16) as usize;
    let mut found = Vec::new();
    for _ in 0..short(end + 10) {
        assert_eq!(word(at), 0x0201_4b50);
        let (flags, method, crc, size) = (short(at + 8), short(at + 10), word(at + 16), word(at + 24) as usize);
        assert_eq!((method, flags & 0x800), (0, 0x800), "stored, named in UTF-8");
        let name_end = at + 46 + short(at + 28);
        let name = String::from_utf8(bytes[at + 46..name_end].to_vec()).unwrap();
        let local = word(at + 42) as usize;
        assert_eq!(word(local), 0x0403_4b50);
        let data = local + 30 + short(local + 26) + short(local + 28);
        let body = bytes[data..data + size].to_vec();
        assert_eq!(crc32fast::hash(&body), crc, "{name}");
        if flags & 8 != 0 {
            assert_eq!([word(data + size), word(data + size + 4)], [0x0807_4b50, crc]);
        }
        found.push((name, body));
        at = name_end + short(at + 30) + short(at + 32);
    }
    found
}

fn entry(name: &str, bytes: &[u8]) -> (String, Vec<u8>) {
    (name.to_string(), bytes.to_vec())
}

#[test]
fn the_list_has_each_backup_newest_first_old_and_new_together() {
    let fixture = made("list", &[("save.bin", b"save")]);
    old_backup(&fixture);
    assert_eq!(fixture.call("POST", "/:api/backup?id=0004000000126300", &[], b"").status, 204);
    let listed = list(&fixture);
    assert_eq!(listed.status, 200);
    let stamps = stamps(&listed);
    assert_eq!(stamps.len(), 3, "{}", listed.text());
    assert_eq!(stamps[2], "20200101-000000");
    let kept = fs::read_to_string(on_host(&fixture, &stamps[1]).join("backup.ini")).unwrap();
    fs::write(on_host(&fixture, &stamps[1]).join("backup.ini"), format!("{kept}keep=forever\n")).unwrap();
    let text = list(&fixture).text().to_string();
    let rows: Vec<&str> = text.split("},{").collect();
    assert!(rows[0].starts_with("{\"backups\":[{\"stamp\":\""), "{}", rows[0]);
    assert!(rows[0].ends_with("\"size\":4,\"kind\":\"3ds\",\"origin\":\"manual\",\"kept\":false"), "{}", rows[0]);
    assert!(rows[1].ends_with("\"size\":4,\"kind\":\"3ds\",\"origin\":\"manual\",\"kept\":true"), "{}", rows[1]);
    let default = Settings::default();
    let when = time::format_moment_tight(1_577_836_800, default.date, default.time, default.language);
    let old = format!(
        "\"stamp\":\"20200101-000000\",\"made\":1577836800,\"when\":\"{when}\",\"size\":8,\"kind\":null,\"origin\":null,\"kept\":false}}]}}"
    );
    assert_eq!(rows[2], old);
    assert_eq!(list(&fixture).headers["content-type"], "application/json; charset=utf-8");
}

#[test]
fn a_rows_moment_follows_the_consoles_date_and_time_settings() {
    let settings = Settings { date: DateFormat::DayMonthNameYear, time: TimeFormat::TwelveHour, ..quiet() };
    let fixture = Fixture::configured(&settings, console("list-when", &[("save.bin", b"save")]), None);
    old_backup(&fixture);
    let text = list(&fixture).text().to_string();
    let when = time::format_moment_tight(1_577_836_800, settings.date, settings.time, settings.language);
    assert!(text.contains(&format!("\"made\":1577836800,\"when\":\"{when}\"")), "{text}");
    assert!(when.ends_with(" AM") && when.contains(' '), "{when}");
}

#[test]
fn a_game_without_backups_lists_none_and_an_unknown_one_is_refused() {
    let fixture = Fixture::configured(&quiet(), console("list-none", &[("save.bin", b"save")]), None);
    assert_eq!(list(&fixture).text(), "{\"backups\":[]}");
    assert_eq!(fixture.call("GET", "/:api/backups?id=0004000000055D00", &[], b"").status, 404);
    assert_eq!(fixture.call("GET", "/:api/backups?id=zz", &[], b"").status, 400);
    assert_eq!(fixture.call("GET", "/:api/backups", &[], b"").status, 400);
}

#[test]
fn a_new_backup_downloads_as_a_zip_named_for_the_game_and_its_time() {
    let fixture = made("zip-new", &[("save.bin", b"save"), ("slot/2.bin", b"second")]);
    let stamp = stamps(&list(&fixture)).remove(0);
    let zip = fixture.call("GET", &zip_path(&stamp), &[], b"");
    assert_eq!(zip.status, 200);
    assert_eq!(zip.headers["content-type"], "application/zip");
    assert_eq!(zip.headers["content-length"], zip.body.len().to_string());
    let name = format!("Skyglider%20Resort%200004000000126300%20{stamp}.zip");
    assert_eq!(zip.headers["content-disposition"], format!("attachment; filename*=UTF-8''{name}"));
    let notes = fs::read(on_host(&fixture, &stamp).join("backup.ini")).unwrap();
    let expected = [
        entry("backup.ini", &notes),
        entry("save/", b""),
        entry("save/save.bin", b"save"),
        entry("save/slot/", b""),
        entry("save/slot/2.bin", b"second"),
    ];
    assert_eq!(unzip(&zip.body), expected);
    wait_until(|| rows(&fixture).iter().any(|row| row.0 == Kind::Download));
    let path = format!("{}/3ds/0004000000126300 {NAME}/{stamp}", dirs::SAVES);
    let shown = (Kind::Download, path, zip.body.len() as u64, JobEnd::Done);
    assert_eq!(rows(&fixture).iter().filter(|row| row.0 == Kind::Download).collect::<Vec<_>>(), [&shown]);
    assert!(fixture.state.transfers().is_empty());
}

#[test]
fn an_old_backup_downloads_as_its_plain_files_and_no_header_hides_it() {
    let fixture = made("zip-old", &[("save.bin", b"save")]);
    old_backup(&fixture);
    let zip = fixture.call("GET", &zip_path("20200101-000000"), &[("X-Unlisted", "1")], b"");
    assert_eq!(zip.status, 200);
    assert_eq!(unzip(&zip.body), [entry("main.sav", b"old"), entry("slot/", b""), entry("slot/2.sav", b"older")]);
    assert!(zip.headers["content-disposition"].contains("20200101-000000.zip"));
    wait_until(|| rows(&fixture).iter().any(|row| row.0 == Kind::Download));
    assert!(fixture.state.transfers().is_empty());
}

#[test]
fn a_save_of_many_blocks_arrives_whole() {
    let big: Vec<u8> = (0..24_000_000u32).map(|n| (n % 251) as u8 ^ (n / 4096) as u8).collect();
    let fixture = made("zip-big", &[("big.bin", &big), ("small.bin", b"x")]);
    let stamp = stamps(&list(&fixture)).remove(0);
    let zip = fixture.call("GET", &zip_path(&stamp), &[], b"");
    assert_eq!(zip.status, 200);
    let files = unzip(&zip.body);
    assert_eq!(files.iter().find(|file| file.0 == "save/big.bin").map(|file| file.1 == big), Some(true));
    assert_eq!(zip.headers["content-length"], zip.body.len().to_string());
}

#[test]
fn a_damaged_backup_answers_the_failure_and_sends_no_zip() {
    let fixture = made("zip-damaged", &[("save.bin", b"save")]);
    let stamp = stamps(&list(&fixture)).remove(0);
    fs::write(on_host(&fixture, &stamp).join("save/save.bin"), b"sav3").unwrap();
    let refused = fixture.call("GET", &zip_path(&stamp), &[], b"");
    assert_eq!(refused.status, 415);
    assert!(refused.text().starts_with("{\"code\":\"backup_damaged\""), "{}", refused.text());
    assert_ne!(refused.headers.get("content-type").map(String::as_str), Some("application/zip"));
    wait_until(|| fixture.state.transfers().is_empty());
    let download: Vec<_> = rows(&fixture).into_iter().filter(|row| row.0 == Kind::Download).collect();
    assert!(
        matches!(download.as_slice(), [(_, _, 0, JobEnd::Failed(fault))] if fault.failure == Failure::BackupDamaged)
    );
}

#[test]
fn a_backup_that_is_not_there_is_not_found() {
    let fixture = made("zip-missing", &[("save.bin", b"save")]);
    for path in [
        zip_path("20200101-000000"),
        zip_path("..%2F..%2Fsaves"),
        zip_path(""),
        "/:api/backups/zip?id=0004000000126300".to_string(),
        "/:api/backups/zip?id=0004000000055D00&stamp=x".to_string(),
    ] {
        assert_eq!(fixture.call("GET", &path, &[], b"").status, 404, "{path}");
    }
    assert_eq!(fixture.call("GET", "/:api/backups/zip?stamp=x", &[], b"").status, 400);
    assert_eq!(fixture.call("POST", "/:api/backups/zip?id=0004000000126300", &[], b"").status, 405);
    assert!(rows(&fixture).iter().all(|row| row.0 != Kind::Download));
}

/// `.bin` opens so far; reads wait from `HOLD_FROM` on.
static OPENS: AtomicUsize = AtomicUsize::new(0);
static HOLD_FROM: AtomicUsize = AtomicUsize::new(usize::MAX);
static RELEASED: AtomicBool = AtomicBool::new(true);
/// A read waits for `RELEASED`.
static WAITING: AtomicBool = AtomicBool::new(false);
/// Tests that hold reads run one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

/// A card whose chosen files read only once released.
struct Gated(HostFs);

struct GatedFile {
    file: Box<dyn FileRead>,
    is_held: bool,
}

impl FileRead for GatedFile {
    fn size(&self) -> u64 {
        self.file.size()
    }
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        while self.is_held && !RELEASED.load(Ordering::Acquire) {
            WAITING.store(true, Ordering::Release);
            std::thread::sleep(Duration::from_millis(2));
        }
        self.file.read_at(offset, buffer)
    }
}

impl Fs for Gated {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.0.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.0.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        let file = self.0.open(path)?;
        let is_held = Path::new(path).extension().is_some_and(|extension| extension == "bin")
            && OPENS.fetch_add(1, Ordering::AcqRel) + 1 >= HOLD_FROM.load(Ordering::Acquire);
        Ok(Box::new(GatedFile { file, is_held }))
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.0.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.0.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.0.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.0.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.0.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.0.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.0.space()
    }
}

/// Keeps gate tests apart; frees the reads at the end.
struct Gate {
    _serial: MutexGuard<'static, ()>,
}

impl Gate {
    fn take() -> Gate {
        Gate { _serial: SERIAL.lock().unwrap_or_else(PoisonError::into_inner) }
    }

    /// The `nth` `.bin` file opened from now on waits.
    fn hold(nth: usize) {
        WAITING.store(false, Ordering::Release);
        RELEASED.store(false, Ordering::Release);
        HOLD_FROM.store(OPENS.load(Ordering::Acquire) + nth, Ordering::Release);
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        RELEASED.store(true, Ordering::Release);
        HOLD_FROM.store(usize::MAX, Ordering::Release);
    }
}

/// A fixture over the gated card, one backup made.
fn gated(test: &str, files: &[(&str, &[u8])]) -> Fixture {
    let fixture = Fixture::over(&quiet(), console(test, files), None, |card| Arc::new(Gated(card)));
    assert_eq!(fixture.call("POST", "/:api/backup?id=0004000000126300", &[], b"").status, 204);
    fixture
}

/// Sends the request; reads the head, not the body.
fn started(fixture: &Fixture, stamp: &str) -> (Client, u16, HashMap<String, String>) {
    let mut client = fixture.connect();
    client.send(format!("GET {} HTTP/1.1\r\nHost: x\r\n\r\n", zip_path(stamp)).as_bytes());
    let mut line = String::new();
    client.input.read_line(&mut line).unwrap();
    let status = line.split_whitespace().nth(1).unwrap().parse().unwrap();
    let mut headers = HashMap::new();
    loop {
        line.clear();
        client.input.read_line(&mut line).unwrap();
        let Some((name, value)) = line.trim_end().split_once(':') else { break };
        headers.insert(name.to_ascii_lowercase(), value.trim().to_string());
    }
    (client, status, headers)
}

/// What the client gets of the body before hang-up.
fn rest(client: &mut Client) -> usize {
    let mut rest = Vec::new();
    let _ = client.input.read_to_end(&mut rest);
    rest.len()
}

#[test]
fn a_cancelled_download_stops_where_it_is_and_leaves_a_cancelled_row() {
    let _gate = Gate::take();
    let fixture = gated("zip-cancel", &[("save.bin", b"save")]);
    let stamp = stamps(&list(&fixture)).remove(0);
    Gate::hold(2);
    let (mut client, status, headers) = started(&fixture, &stamp);
    assert_eq!(status, 200);
    wait_until(|| WAITING.load(Ordering::Acquire));
    assert_eq!(fixture.state.transfers().len(), 1);
    assert_eq!(fixture.call("POST", "/:api/cancel?every=1", &[], b"").text(), "{\"cancelled\":1,\"skipped\":0}");
    RELEASED.store(true, Ordering::Release);
    let length: usize = headers["content-length"].parse().unwrap();
    assert!(rest(&mut client) < length);
    wait_until(|| fixture.state.transfers().is_empty());
    wait_until(|| rows(&fixture).iter().any(|row| row.0 == Kind::Download));
    let ended: Vec<JobEnd> =
        rows(&fixture).into_iter().filter(|row| row.0 == Kind::Download).map(|row| row.3).collect();
    assert!(matches!(ended.as_slice(), [JobEnd::Cancelled]), "{ended:?}");
}

#[test]
fn a_backup_removed_while_it_streams_ends_the_download_with_a_failure() {
    let _gate = Gate::take();
    let fixture = gated("zip-removed", &[("a.bin", b"first"), ("b.bin", b"second")]);
    let stamp = stamps(&list(&fixture)).remove(0);
    Gate::hold(3);
    let (mut client, status, headers) = started(&fixture, &stamp);
    assert_eq!(status, 200);
    wait_until(|| WAITING.load(Ordering::Acquire));
    fs::remove_dir_all(on_host(&fixture, &stamp)).unwrap();
    RELEASED.store(true, Ordering::Release);
    let length: usize = headers["content-length"].parse().unwrap();
    assert!(rest(&mut client) < length);
    wait_until(|| fixture.state.transfers().is_empty());
    wait_until(|| rows(&fixture).iter().any(|row| row.0 == Kind::Download));
    let ended: Vec<JobEnd> =
        rows(&fixture).into_iter().filter(|row| row.0 == Kind::Download).map(|row| row.3).collect();
    assert!(matches!(ended.as_slice(), [JobEnd::Failed(fault)] if fault.failure == Failure::NotFound), "{ended:?}");
    assert_eq!(stamps(&list(&fixture)), Vec::<String>::new());
}
