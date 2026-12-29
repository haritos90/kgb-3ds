//! Concurrency, shutdown, own-title, HTTP fault, and cache-pass tests.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use lang::Language;

use super::super::jobs::{
    BuildWrapperRequest, CoreSource, CoreTemplateSource, CoreUpdateOptions, RemoveWrapperRequest,
    install_wrapper_with_source, run_core_updates, uninstall_wrapper_to_target,
};
use super::{
    BASE_URL, CoreFetcher, MockFetcher, StopRef, SyncError, build_fixture, live_wrapper_title, manifest_row,
    seed_live_wrappers, signed_manifest, temp_fs, test_state, test_sync,
};
use crate::card;
use crate::emu::prefs::LaunchTarget;
use crate::failure::Failure;
use crate::host::HostSystem;
use crate::lock::LockExt;
use crate::platform::{Entry, FileRead, FileWrite, Fs, InstallMode, Media, Space, Titles};
use crate::state::{Finished, Job, JobEnd, Kind, Reach, State, Subject};
use crate::wrap::cia::unsigned_cert_chain;
use crate::wrap::updates::InstalledWrapper;

const ROM_GB: &str = "/roms/gb/Starlight Harbor.gb";
const ROM_GB_TWO: &str = "/roms/gb/Harbor Nights.gb";
const ROM_GB_THREE: &str = "/roms/gb/Current Tide.gb";

fn seed_file(root: &std::path::Path, rel: &str, bytes: &[u8]) {
    let full = root.join(rel.trim_start_matches('/'));
    if let Some(parent) = full.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(full, bytes).unwrap();
}

fn wrapper(id: u64, core: &str, core_ver: u16, rom_path: &str, name: &str) -> InstalledWrapper {
    InstalledWrapper {
        title_id: id,
        core: core.into(),
        core_ver,
        rom_path: rom_path.into(),
        short_name: name.into(),
        long_name: name.into(),
        publisher: "Game Boy".into(),
        icon_rgb8: None,
    }
}

struct StatusFetcher(u32);

impl CoreFetcher for StatusFetcher {
    fn fetch_small(&self, _: &str, _: usize, _: StopRef<'_>) -> Result<Vec<u8>, SyncError> {
        Err(SyncError::HttpStatus(self.0))
    }

    fn stream_to_writer(&self, _: &str, _: u64, _: &mut dyn io::Write, _: StopRef<'_>) -> Result<u64, SyncError> {
        Err(SyncError::HttpStatus(self.0))
    }
}

struct ClosingFetcher(Arc<State>);

impl CoreFetcher for ClosingFetcher {
    fn fetch_small(&self, _: &str, _: usize, _: StopRef<'_>) -> Result<Vec<u8>, SyncError> {
        self.0.begin_closing();
        Err(SyncError::Cancelled)
    }

    fn stream_to_writer(&self, _: &str, _: u64, _: &mut dyn io::Write, _: StopRef<'_>) -> Result<u64, SyncError> {
        self.0.begin_closing();
        Err(SyncError::Cancelled)
    }
}

struct CountingRead {
    inner: Box<dyn FileRead>,
    counted: Option<Arc<AtomicU64>>,
}

impl FileRead for CountingRead {
    fn size(&self) -> u64 {
        self.inner.size()
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read_at(offset, buffer)?;
        if let Some(counter) = &self.counted {
            counter.fetch_add(n as u64, Ordering::Relaxed);
        }
        Ok(n)
    }
}

struct CountingKctFs<'a> {
    inner: &'a dyn Fs,
    kct_opens: Arc<AtomicUsize>,
    kct_bytes_read: Arc<AtomicU64>,
}

impl Fs for CountingKctFs<'_> {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        let inner = self.inner.open(path)?;
        let counted =
            std::path::Path::new(path).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("kct")).then(|| {
                self.kct_opens.fetch_add(1, Ordering::Relaxed);
                self.kct_bytes_read.clone()
            });
        Ok(Box::new(CountingRead { inner, counted }))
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
fn wrapper_jobs_mutually_exclude_core_updates_and_launch_as() {
    let (root, fs) = temp_fs("jobs-mutual-exclusion");
    seed_file(&root, ROM_GB, b"GB-ROM");
    let state = test_state();
    let host = HostSystem::default();
    let sync = test_sync();
    let chain = unsigned_cert_chain();
    let gb = build_fixture("gambatte", 2, false, 4096);
    let (_, _, manifest) = signed_manifest(1_800_000_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true)]);
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), gb.bytes.clone())]);
    let source = CoreSource { sync: &sync, manifest: &manifest, fetcher: &fetcher };
    let item = wrapper(0x0004_0000_0F31_0100, "gambatte", 1, ROM_GB, "Starlight");
    seed_live_wrappers(&host, std::slice::from_ref(&item));

    // Active install blocks batch update, Launch as install, and uninstall.
    let active_install = state.begin(Job::new(Kind::Install, Subject::Title("Busy".into())), 1, Reach::Anywhere);
    let opts = CoreUpdateOptions { cert_chain: &chain, is_new_3ds: false, job_name: "Core updates" };
    let err = run_core_updates(&fs, &host, &host, &state, &source, std::slice::from_ref(&item), &opts).unwrap_err();
    assert_eq!(err, Failure::AlreadyRunning);

    let build_req = BuildWrapperRequest {
        rom_path: ROM_GB.into(),
        short_name: "Starlight".into(),
        long_name: "Starlight".into(),
        publisher: "Game Boy".into(),
        system_key: "gb",
        core_key: "gambatte",
        existing_title_id: None,
        icon_rgb8: None,
        is_new_3ds: false,
        cert_chain: &chain,
    };
    let err = install_wrapper_with_source(
        &fs,
        &host,
        &host,
        &state,
        &build_req,
        &CoreTemplateSource::Manifest(&source),
        || Ok(chain.clone()),
    )
    .unwrap_err();
    assert_eq!(err.failure, Failure::AlreadyRunning);

    let remove_req = RemoveWrapperRequest {
        title_id: item.title_id,
        media: Media::Sd,
        size: 1024,
        name: "Starlight".into(),
        rom_path: ROM_GB.into(),
        target: LaunchTarget::RomFolder { core: Some("gambatte".into()) },
    };
    let err = uninstall_wrapper_to_target(&fs, &host, &state, &remove_req).unwrap_err();
    assert_eq!(err.failure, Failure::AlreadyRunning);
    active_install.end(JobEnd::Done);

    // Active uninstall also blocks batch update and Launch as install.
    let active_uninstall = state.begin(Job::new(Kind::Uninstall, Subject::Title("Gone".into())), 1, Reach::Anywhere);
    let err = run_core_updates(&fs, &host, &host, &state, &source, std::slice::from_ref(&item), &opts).unwrap_err();
    assert_eq!(err, Failure::AlreadyRunning);
    let err = install_wrapper_with_source(
        &fs,
        &host,
        &host,
        &state,
        &build_req,
        &CoreTemplateSource::Manifest(&source),
        || Ok(chain.clone()),
    )
    .unwrap_err();
    assert_eq!(err.failure, Failure::AlreadyRunning);
    active_uninstall.end(JobEnd::Done);

    assert!(host.install_modes.locked().is_empty());
    assert_eq!(fetcher.call_count(), 0);
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn run_core_updates_skips_switched_uninstalled_and_custom_own_titles() {
    let (root, fs) = temp_fs("jobs-live-reverify-own");
    for path in [ROM_GB, ROM_GB_TWO, ROM_GB_THREE] {
        seed_file(&root, path, b"GB-ROM");
    }
    let state = test_state();
    let custom_own = 0x0004_0000_0F32_9900;
    let mut host = HostSystem::default();
    host.own = Some((custom_own, Media::Sd));

    let live_one = wrapper(0x0004_0000_0F32_0100, "gambatte", 1, ROM_GB, "Live One");
    let switched = wrapper(0x0004_0000_0F32_0200, "gambatte", 1, ROM_GB_TWO, "Switched");
    let deleted = wrapper(0x0004_0000_0F32_0300, "gambatte", 1, ROM_GB_THREE, "Deleted");
    let own_wrap = wrapper(custom_own, "gambatte", 1, ROM_GB, "Own App");

    // Live titles keep live_one, switch one, omit one, include own.
    host.add_title(live_wrapper_title(&live_one));
    host.add_title(live_wrapper_title(&wrapper(switched.title_id, "gearboy", 2, ROM_GB_TWO, "Switched")));
    host.add_title(live_wrapper_title(&own_wrap));

    let sync = test_sync();
    let chain = unsigned_cert_chain();
    let gb = build_fixture("gambatte", 3, false, 4096);
    let (_, _, manifest) = signed_manifest(1_800_000_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true)]);
    let fetcher = MockFetcher::new(vec![(format!("{BASE_URL}/gambatte.kct"), gb.bytes)]);
    let source = CoreSource { sync: &sync, manifest: &manifest, fetcher: &fetcher };
    let opts = CoreUpdateOptions { cert_chain: &chain, is_new_3ds: false, job_name: "Core updates" };

    let report = run_core_updates(
        &fs,
        &host,
        &host,
        &state,
        &source,
        &[live_one.clone(), switched.clone(), deleted.clone(), own_wrap],
        &opts,
    )
    .unwrap();
    assert_eq!((report.updated, report.failed, report.cancelled), (1, 0, 0));
    assert_eq!(*host.install_modes.locked(), [InstallMode::Overwrite]);
    let installed_ids: Vec<u64> = host.titles(false).unwrap().into_iter().map(|title| title.id).collect();
    assert!(installed_ids.contains(&live_one.title_id));
    assert!(installed_ids.contains(&switched.title_id));
    assert!(!installed_ids.contains(&deleted.title_id), "deleted wrapper must never be resurrected");
    assert!(installed_ids.contains(&custom_own));
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn http_errors_preserve_host_and_status_in_batch_and_convert_faults() {
    let (root, fs) = temp_fs("jobs-http-fault");
    seed_file(&root, ROM_GB, b"GB-ROM");
    let state = test_state();
    let host = HostSystem::default();
    let sync = test_sync();
    let chain = unsigned_cert_chain();
    let gb = build_fixture("gambatte", 2, false, 4096);
    let (_, _, manifest) = signed_manifest(1_800_000_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true)]);
    let fetcher = StatusFetcher(503);
    let source = CoreSource { sync: &sync, manifest: &manifest, fetcher: &fetcher };
    let item = wrapper(0x0004_0000_0F33_0100, "gambatte", 1, ROM_GB, "Starlight");
    seed_live_wrappers(&host, std::slice::from_ref(&item));

    let opts = CoreUpdateOptions { cert_chain: &chain, is_new_3ds: false, job_name: "Core updates" };
    let report = run_core_updates(&fs, &host, &host, &state, &source, &[item], &opts).unwrap();
    assert_eq!(report.failed, 1);
    let fault = report.first_fault.expect("first_fault recorded");
    let cause = fault.cause(Language::DEFAULT);
    assert!(cause.contains("503") && cause.contains("cdn.example"), "{cause}");
    assert!(!cause.contains("()"), "{cause}");

    // Same for Launch as ConvertError over live source.
    let req = BuildWrapperRequest {
        rom_path: ROM_GB.into(),
        short_name: "Starlight".into(),
        long_name: "Starlight".into(),
        publisher: "Game Boy".into(),
        system_key: "gb",
        core_key: "gambatte",
        existing_title_id: None,
        icon_rgb8: None,
        is_new_3ds: false,
        cert_chain: &chain,
    };
    let live = CoreTemplateSource::Live { sync: &sync, fetcher: &fetcher, allow_network: true };
    let err = install_wrapper_with_source(&fs, &host, &host, &state, &req, &live, || Ok(chain.clone())).unwrap_err();
    let convert_cause = err.fault.cause(Language::DEFAULT);
    assert!(convert_cause.contains("503") && convert_cause.contains("cdn.example"), "{convert_cause}");
    assert!(!convert_cause.contains("()"), "{convert_cause}");
    assert!(state.finished().into_iter().any(|item| matches!(
        item,
        Finished::Job(done)
            if matches!(&done.end, JobEnd::Failed(job_fault) if job_fault.cause(Language::DEFAULT).contains("503"))
    )));
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn state_closing_aborts_core_updates_and_install_without_opening_am() {
    let (root, fs) = temp_fs("jobs-closing");
    seed_file(&root, ROM_GB, b"GB-ROM");
    let state = test_state();
    let host = HostSystem::default();
    let sync = test_sync();
    let chain = unsigned_cert_chain();
    let gb = build_fixture("gambatte", 2, false, 4096);
    let (_, _, manifest) = signed_manifest(1_800_000_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true)]);
    let fetcher = ClosingFetcher(state.clone());
    let source = CoreSource { sync: &sync, manifest: &manifest, fetcher: &fetcher };
    let item = wrapper(0x0004_0000_0F34_0100, "gambatte", 1, ROM_GB, "Starlight");
    seed_live_wrappers(&host, std::slice::from_ref(&item));

    // Closing mid-fetch cancels cleanly without opening AM.
    let opts = CoreUpdateOptions { cert_chain: &chain, is_new_3ds: false, job_name: "Core updates" };
    let report = run_core_updates(&fs, &host, &host, &state, &source, std::slice::from_ref(&item), &opts).unwrap();
    assert_eq!((report.updated, report.failed, report.cancelled), (0, 0, 1));
    assert!(host.install_modes.locked().is_empty());

    // Already closing aborts immediately before network or AM.
    let err = run_core_updates(&fs, &host, &host, &state, &source, &[item], &opts).unwrap_err();
    assert_eq!(err, Failure::Cancelled);
    let req = BuildWrapperRequest {
        rom_path: ROM_GB.into(),
        short_name: "Starlight".into(),
        long_name: "Starlight".into(),
        publisher: "Game Boy".into(),
        system_key: "gb",
        core_key: "gambatte",
        existing_title_id: None,
        icon_rgb8: None,
        is_new_3ds: false,
        cert_chain: &chain,
    };
    let err =
        install_wrapper_with_source(&fs, &host, &host, &state, &req, &CoreTemplateSource::Manifest(&source), || {
            Ok(chain.clone())
        })
        .unwrap_err();
    assert_eq!(err.failure, Failure::Cancelled);
    assert!(host.install_modes.locked().is_empty());
    std::fs::remove_dir_all(&root).ok();
}

#[test]
fn live_cache_hit_verifies_kct_in_one_hash_pass() {
    let (root, fs) = temp_fs("jobs-single-pass-kct");
    seed_file(&root, ROM_GB, b"GB-ROM");
    let state = test_state();
    let host = HostSystem::default();
    let sync = test_sync();
    let chain = unsigned_cert_chain();
    let gb = build_fixture("gambatte", 2, false, 32_768);
    let (tsv, sig, _) = signed_manifest(1_800_000_000, &[manifest_row("gambatte", &gb, "gambatte.kct", true)]);

    sync.cache().save_manifest(&fs, &tsv, &sig).unwrap();
    let kct_path = sync.cache().kct_path("gambatte").unwrap();
    card::write_whole(&fs, &kct_path, &gb.bytes).unwrap();

    let kct_opens = Arc::new(AtomicUsize::new(0));
    let read_bytes = Arc::new(AtomicU64::new(0));
    let counted_fs = CountingKctFs { inner: &fs, kct_opens: kct_opens.clone(), kct_bytes_read: read_bytes.clone() };
    let fetcher = MockFetcher::new(Vec::new());
    let live = CoreTemplateSource::Live { sync: &sync, fetcher: &fetcher, allow_network: true };
    let req = BuildWrapperRequest {
        rom_path: ROM_GB.into(),
        short_name: "Starlight".into(),
        long_name: "Starlight".into(),
        publisher: "Game Boy".into(),
        system_key: "gb",
        core_key: "gambatte",
        existing_title_id: None,
        icon_rgb8: None,
        is_new_3ds: false,
        cert_chain: &chain,
    };

    install_wrapper_with_source(&counted_fs, &host, &host, &state, &req, &live, || Ok(chain.clone())).unwrap();
    assert_eq!(fetcher.call_count(), 0);
    assert_eq!(kct_opens.load(Ordering::Relaxed), 1, "cache hit opens kct once");
    // One full-file verify pass plus two CIA code streaming passes.
    let expected = gb.bytes.len() as u64 + 2 * u64::from(gb.code_blz_bytes);
    assert_eq!(read_bytes.load(Ordering::Relaxed), expected);
    std::fs::remove_dir_all(&root).ok();
}
