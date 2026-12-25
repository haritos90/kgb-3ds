//! Extracting card archives through the API.

use std::fs;
use std::io::{self, Cursor};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use server::archive::pack::Zip;
use server::config::Settings;
use server::failure::Failure;
use server::host::{HostFs, HostSystem};
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use server::state::{Finished, JobEnd, Kind};
use sevenz_rust2::encoder_options::Lzma2Options;
use sevenz_rust2::{ArchiveEntry, ArchiveWriter};

use crate::fixture::{Fixture, wait_until};
use crate::small_card::{SmallCard, UNKNOWN};

/// A stored ZIP holding one file.
pub fn archive(name: &str, contents: &[u8]) -> Vec<u8> {
    let mut zip = Zip::new(0);
    let mut bytes = zip.begin(name);
    bytes.extend(contents);
    bytes.extend(zip.end(crc32fast::hash(contents), contents.len() as u64));
    bytes.extend(zip.finish());
    bytes
}

/// A 7z whose decoder dictionary exceeds the job's budget.
fn large_dictionary() -> Vec<u8> {
    let mut options = Lzma2Options::from_level(1);
    options.set_dictionary_size(64 << 20);
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    writer.set_content_methods(vec![options.into()]);
    writer.push_archive_entry(ArchiveEntry::new_file("a.txt"), Some(&b"a"[..])).unwrap();
    writer.finish().unwrap().into_inner()
}

/// A RAR larger than the job's in-memory budget.
fn large_rar() -> Vec<u8> {
    let mut builder = rar_codec::ArchiveBuilder::new();
    let contents = vec![0; 64 << 20];
    builder.add_stored("big.bin", &contents).unwrap();
    drop(contents);
    builder.finish()
}

fn has_ended(fixture: &Fixture, kind: Kind) -> bool {
    fixture.state.finished().into_iter().any(|item| matches!(item, Finished::Job(job) if job.job.kind == kind))
}

#[test]
fn an_archive_on_the_card_extracts_as_a_background_job() {
    let fixture = Fixture::new();
    let packed = archive("docs/read me.txt", b"from the network");
    fs::write(fixture.root.join("pack.zip"), packed).unwrap();
    let started = fixture.call("POST", "/:api/extract?path=/pack.zip", &[], b"");
    assert_eq!((started.status, started.text()), (202, "{\"queued\":true}"));
    wait_until(|| has_ended(&fixture, Kind::Extract));
    assert_eq!(fs::read(fixture.root.join("pack/docs/read me.txt")).unwrap(), b"from the network");
    assert!(fixture.root.join("pack.zip").exists());
    assert!(fixture.state.transfers().is_empty());
    let finished = fixture.state.finished();
    assert!(
        matches!(finished.as_slice(), [Finished::Job(job)] if job.job.kind == Kind::Extract && job.end == JobEnd::Done)
    );
}

#[test]
fn an_archive_whose_folder_does_not_read_is_refused_at_once() {
    let quiet = Settings { is_pin_enabled: false, ..Settings::default() };
    let fixture = Fixture::over(&quiet, HostSystem::default(), None, |fs| Arc::new(SmallCard::<{ 1 << 20 }>::new(fs)));
    fs::write(fixture.root.join(format!("{UNKNOWN}.zip")), archive("a.txt", b"a")).unwrap();
    let refused = fixture.call("POST", &format!("/:api/extract?path=/{UNKNOWN}.zip"), &[], b"");
    assert_eq!(refused.status, 403, "{}", refused.text());
    assert!(fixture.state.finished().is_empty());
}

static AT_OUTPUT: AtomicBool = AtomicBool::new(false);
static RELEASE_OUTPUT: AtomicBool = AtomicBool::new(false);

/// A card that holds the extraction at its output file.
struct WaitingFs(HostFs);

impl Fs for WaitingFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.0.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.0.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.0.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let file = self.0.create(path, size)?;
        if path.ends_with("/big.bin") {
            AT_OUTPUT.store(true, Ordering::Release);
            let start = Instant::now();
            while !RELEASE_OUTPUT.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        Ok(file)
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

#[test]
fn an_extract_is_listed_and_the_cancel_route_stops_it() {
    AT_OUTPUT.store(false, Ordering::Release);
    RELEASE_OUTPUT.store(false, Ordering::Release);
    let fixture =
        Fixture::over(&Settings { is_pin_enabled: false, ..Settings::default() }, HostSystem::default(), None, |fs| {
            Arc::new(WaitingFs(fs))
        });
    let packed = archive("big.bin", b"not written after cancellation");
    fs::write(fixture.root.join("slow.zip"), packed).unwrap();
    assert_eq!(fixture.call("POST", "/:api/extract?path=/slow.zip", &[], b"").status, 202);
    wait_until(|| AT_OUTPUT.load(Ordering::Acquire));
    let listed = fixture.call("GET", "/:api/transfers", &[], b"");
    assert!(listed.text().contains("\"job\":\"extract\""), "{}", listed.text());
    assert!(listed.text().contains("\"name\":\"Extract slow.zip\""), "{}", listed.text());
    // Started from the network, the network may cancel it.
    assert!(listed.text().contains("\"console_only\":false"), "{}", listed.text());
    let id = fixture.state.transfers().iter().find(|transfer| transfer.job().kind == Kind::Extract).unwrap().id();
    let cancelled = fixture.call("POST", &format!("/:api/cancel?id={id}"), &[], b"");
    assert_eq!(cancelled.text(), "{\"cancelled\":1,\"skipped\":0}");
    RELEASE_OUTPUT.store(true, Ordering::Release);
    wait_until(|| has_ended(&fixture, Kind::Extract));
    assert!(fixture.state.transfers().is_empty());
    assert!(fixture.root.join("slow.zip").exists() && !fixture.root.join("slow").exists());
    let is_left = |name: &str| name.contains("slow") && name != "slow.zip";
    let names = fs::read_dir(&fixture.root).unwrap().map(|entry| entry.unwrap().file_name());
    assert_eq!(names.filter(|name| is_left(&name.to_string_lossy())).count(), 0, "a half stays beside the archive");
    let finished = fixture.state.finished();
    assert!(
        matches!(finished.as_slice(), [Finished::Job(job)] if job.job.kind == Kind::Extract && job.end == JobEnd::Cancelled)
    );
}

#[test]
fn extract_refusals_use_the_api_failures_and_start_no_job() {
    let fixture = Fixture::new();
    fs::write(fixture.root.join("notes.txt"), b"plain").unwrap();
    fs::write(fixture.root.join("taken.zip"), archive("a.txt", b"a")).unwrap();
    fs::write(fixture.root.join("broken.zip"), b"not a ZIP").unwrap();
    let mut too_large = archive("a.txt", b"a");
    let count_at = too_large.len() - 12;
    too_large[count_at..count_at + 2].copy_from_slice(&u16::MAX.to_le_bytes());
    fs::write(fixture.root.join("too-large.zip"), too_large).unwrap();
    fs::write(fixture.root.join("too-large.7z"), large_dictionary()).unwrap();
    fs::write(fixture.root.join("too-large.rar"), large_rar()).unwrap();
    fs::create_dir(fixture.root.join("taken")).unwrap();
    let asks: [(&str, u16, &str, &[&str]); 12] = [
        ("/:api/extract", 400, "missing_path", &[]),
        ("/:api/extract?path=relative.zip", 404, "not_found", &[]),
        ("/:api/extract?path=/../outside.zip", 400, "invalid_path", &[]),
        ("/:api/extract?path=sdmc%3A%2Foutside.zip", 400, "invalid_path", &[]),
        ("/:api/extract?path=/missing.zip", 404, "not_found", &[]),
        ("/:api/extract?path=/notes.txt", 415, "not_an_archive", &[]),
        ("/:api/extract?path=/broken.zip", 415, "not_an_archive", &[]),
        ("/:api/extract?path=/too-large.zip", 413, "archive_too_large", &[]),
        (
            "/:api/extract?path=/too-large.7z",
            413,
            "archive_too_large",
            &["EXTRACT too-large.7z: dictionary 64.0M too big", "repack at ", " or ZIP"],
        ),
        (
            "/:api/extract?path=/too-large.rar",
            413,
            "archive_too_large",
            &[
                "EXTRACT too-large.rar: too large to unpack here",
                "repack as ZIP or 7z",
                "Archive size: 64.0M",
                "Fits on this console: ",
                " or less",
            ],
        ),
        ("/:api/extract?path=/taken", 409, "not_a_file", &[]),
        ("/:api/extract?path=/taken.zip", 409, "exists", &[]),
    ];
    for (path, status, code, details) in asks {
        let refused = fixture.call("POST", path, &[], b"");
        assert_eq!(refused.status, status, "{path}: {}", refused.text());
        assert!(refused.text().starts_with(&format!("{{\"code\":\"{code}\"")), "{path}: {}", refused.text());
        for detail in details {
            assert!(refused.text().contains(detail), "{path}: {detail}: {}", refused.text());
        }
        let marker = match path {
            "/:api/extract?path=/too-large.7z" => Some("repack at "),
            "/:api/extract?path=/too-large.rar" => Some("console: "),
            _ => None,
        };
        if let Some(marker) = marker {
            let advised = refused.text().split(marker).nth(1).unwrap().split_whitespace().next().unwrap();
            let number = advised.strip_suffix('M').unwrap().parse::<f64>();
            assert!(number.is_ok_and(|size| size > 0.0), "{path}: {advised}");
        }
    }
    assert_eq!(fixture.call("GET", "/:api/extract?path=/taken.zip", &[], b"").status, 405);
    assert!(fixture.state.transfers().is_empty() && fixture.state.finished().is_empty());
}

#[test]
fn extraction_keeps_archive_entry_and_space_refusals() {
    let fixture = Fixture::new();
    fs::write(fixture.root.join("escape.zip"), archive("../outside.txt", b"no escape")).unwrap();
    assert_eq!(fixture.call("POST", "/:api/extract?path=/escape.zip", &[], b"").status, 202);
    wait_until(|| has_ended(&fixture, Kind::Extract));
    let finished = fixture.state.finished();
    assert!(
        matches!(finished.as_slice(), [Finished::Job(job)] if job.end == JobEnd::Failed(Failure::ArchiveNameRefused.into()))
    );
    assert!(!fixture.root.join("outside.txt").exists() && !fixture.root.join("escape").exists());

    let full = Fixture::configured(
        &Settings { is_pin_enabled: false, ..Settings::default() },
        HostSystem::default(),
        Some(Space { free: 4, total: 100 }),
    );
    fs::write(full.root.join("full.zip"), archive("five.txt", b"12345")).unwrap();
    let refused = full.call("POST", "/:api/extract?path=/full.zip", &[], b"");
    assert_eq!(refused.status, 507, "{}", refused.text());
    assert!(refused.text().contains("\"code\":\"storage_full\""));
    assert!(full.state.transfers().is_empty() && full.state.finished().is_empty());
}

#[test]
fn nothing_is_extracted_out_of_the_undo_space_or_into_it() {
    let fixture = Fixture::new();
    fs::write(fixture.root.join("a.txt"), b"x").unwrap();
    assert_eq!(fixture.call("DELETE", "/a.txt", &[], b"").status, 204);
    let space = fixture.root.join("3ds/kgb/undo");
    fs::write(space.join("1/inside.zip"), archive("b.txt", b"b")).unwrap();
    // Unpacked beside it, this one would land on the space.
    fs::write(fixture.root.join("3ds/kgb/undo.zip"), archive("c.txt", b"c")).unwrap();
    for path in ["/3ds/kgb/undo/1/inside.zip", "/3ds/kgb/undo.zip"] {
        let refused = fixture.call("POST", &format!("/:api/extract?path={path}"), &[], b"");
        assert!(refused.status == 403 && refused.text().contains("\"code\":\"undo_private\""), "{path}");
    }
    assert!(fixture.state.transfers().is_empty() && !has_ended(&fixture, Kind::Extract));
    assert!(!space.join("1/inside/b.txt").exists() && !space.join("c.txt").exists());
}

#[test]
fn extract_requests_take_the_pin() {
    let fixture = Fixture::configured(&Settings::default(), HostSystem::default(), None);
    fs::write(fixture.root.join("signed.zip"), archive("a.txt", b"signed")).unwrap();
    assert_eq!(fixture.call("POST", "/:api/extract?path=/signed.zip", &[], b"").status, 401);
    assert!(!fixture.root.join("signed").exists());
    let right = [("Authorization", "Basic dXNlcjoxMjM0NTY=")];
    assert_eq!(fixture.call("POST", "/:api/extract?path=/signed.zip", &right, b"").status, 202);
    wait_until(|| has_ended(&fixture, Kind::Extract));
    assert_eq!(fs::read(fixture.root.join("signed/a.txt")).unwrap(), b"signed");
}
