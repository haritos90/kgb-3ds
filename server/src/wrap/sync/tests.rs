mod hardening;
mod jobs;
mod jobs_hardening;
mod jobs_races;
mod jobs_safety;
mod kct;
mod manifest;
mod web;

use std::collections::BTreeMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

use super::*;
use crate::bytes::hex;
use crate::config::Settings;
use crate::host::{HostFs, HostSystem};
use crate::platform::{CoreInfo, CoreMode, Media, Runner, Starts, Title};
use crate::signature::tests::{stand_in_key, stand_in_signature};
use crate::state::State;
use crate::wrap::kct::tests::{build_kct_bytes, sample_exheader, valid_meta};
use crate::wrap::kct::{FLAG_BLZ_COMPRESSED, FLAG_HAS_EXHEADER_ACDESC, FLAG_NEW_3DS_ONLY};
use crate::wrap::manifest::{HEADER, Manifest};
use crate::wrap::updates::InstalledWrapper;

const BASE_URL: &str = "https://cdn.example/cores";

fn hex_lower(bytes: &[u8]) -> String {
    hex(bytes).to_ascii_lowercase()
}

fn dotted(octets: [u8; 4]) -> String {
    octets.map(|octet| octet.to_string()).join(".")
}

fn never_stop() -> bool {
    false
}

fn temp_fs(label: &str) -> (PathBuf, HostFs) {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target"), PathBuf::from);
    let root = target.join("wrap-sync-unit").join(label);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(&root).unwrap();
    let fs = HostFs::new(&root).unwrap();
    (root, fs)
}

fn test_state() -> Arc<State> {
    State::new(Settings::default())
}

fn test_sync() -> CoreSync {
    CoreSync::new(BASE_URL, stand_in_key().0, CoreCacheFs::default_root()).unwrap()
}

fn core_req<'a>(manifest: &'a Manifest, core_key: &'a str, is_new_3ds: bool) -> CoreRequest<'a> {
    CoreRequest { manifest, core_key, is_new_3ds }
}

fn live_wrapper_title(wrapper: &InstalledWrapper) -> Title {
    let info = CoreInfo { key: wrapper.core.clone(), version: Some(wrapper.core_ver), mode: CoreMode::Own };
    let starts = Starts {
        path: wrapper.rom_path.clone(),
        is_there: Some(true),
        code: String::new(),
        runner: Runner::Core(info),
    };
    Title {
        id: wrapper.title_id,
        media: Some(Media::Sd),
        name: wrapper.short_name.clone(),
        starts: Some(Arc::new(starts)),
        ..Title::default()
    }
}

fn seed_live_wrappers(host: &HostSystem, wrappers: &[InstalledWrapper]) {
    for wrapper in wrappers {
        host.add_title(live_wrapper_title(wrapper));
    }
}

struct KctFixture {
    bytes: Vec<u8>,
    kct_sha256: [u8; 32],
    code_blz_bytes: u32,
    code_sha256: [u8; 32],
    exheader_sha256: [u8; 32],
    core_ver: u16,
    flags: u32,
}

fn build_fixture(core: &str, core_ver: u16, new_3ds_only: bool, code_len: usize) -> KctFixture {
    let services = ["APT:U", "fs:USER", "ps:ps", "soc:U"];
    let exheader = sample_exheader(&services, 0x03);
    let meta = valid_meta(core_ver, "APT:U,fs:USER,ps:ps,soc:U").replace("core=gambatte", &format!("core={core}"));
    let code: Vec<u8> = (0..code_len).map(|i| ((i * 37 + usize::from(core_ver)) % 251) as u8).collect();
    let mut flags = FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC;
    if new_3ds_only {
        flags |= FLAG_NEW_3DS_ONLY;
    }
    let bytes = build_kct_bytes(core_ver, flags, &meta, &exheader, &code, 200_000);
    KctFixture {
        kct_sha256: Sha256::digest(&bytes).into(),
        code_blz_bytes: code.len() as u32,
        code_sha256: Sha256::digest(&code).into(),
        exheader_sha256: Sha256::digest(exheader).into(),
        core_ver,
        flags,
        bytes,
    }
}

fn manifest_row(core: &str, fix: &KctFixture, path: &str, o3ds_ok: bool) -> String {
    format!(
        "core\t{core}\t{}\t200000\t{}\t{}\t{:#06x}\tpath={path};code_blz_bytes={};code_sha256={};exheader_sha256={};ra_rev=25c29457b6d21076e1c79d9b3b07d63945a24301;core_rev=c0d68b5558324305da54bd5d1a31af66c4b0bf5a;license=GPL-2.0;o3ds_ok={};systems=gb,gbc\n",
        hex_lower(&fix.kct_sha256),
        fix.bytes.len(),
        fix.core_ver,
        fix.flags,
        fix.code_blz_bytes,
        hex_lower(&fix.code_sha256),
        hex_lower(&fix.exheader_sha256),
        u8::from(o3ds_ok),
    )
}

fn signed_manifest(signed_at: u64, rows: &[String]) -> (Vec<u8>, Vec<u8>, Manifest) {
    let mut tsv = format!(
        "{HEADER}\n\
         meta\tschema_version\t1\t0\t0\t0\t0\t\n\
         meta\tsigned_at\t{signed_at}\t0\t0\t0\t0\t\n\
         meta\tra_rev\t25c29457b6d21076e1c79d9b3b07d63945a24301\t0\t0\t0\t0\t\n"
    );
    for row in rows {
        tsv.push_str(row);
    }
    let sig = stand_in_signature(tsv.as_bytes());
    let parsed = Manifest::parse(&tsv).unwrap();
    (tsv.into_bytes(), sig, parsed)
}

struct MockFetcher {
    files: BTreeMap<String, Vec<u8>>,
    calls: Mutex<Vec<String>>,
    chunk_size: usize,
    fail_with: Option<SyncError>,
    chunks_sent: AtomicUsize,
}

impl MockFetcher {
    fn new(entries: Vec<(String, Vec<u8>)>) -> MockFetcher {
        MockFetcher {
            files: entries.into_iter().collect(),
            calls: Mutex::new(Vec::new()),
            chunk_size: 1024,
            fail_with: None,
            chunks_sent: AtomicUsize::new(0),
        }
    }

    fn call_count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

impl CoreFetcher for MockFetcher {
    fn fetch_small(&self, url: &str, max_bytes: usize, stop: StopRef<'_>) -> Result<Vec<u8>, SyncError> {
        self.calls.lock().unwrap().push(url.to_string());
        if stop.is_stopped() {
            return Err(SyncError::Cancelled);
        }
        if let Some(err) = self.fail_with {
            return Err(err);
        }
        let data = self.files.get(url).ok_or(SyncError::HttpStatus(404))?;
        if data.len() > max_bytes {
            return Err(SyncError::TooLarge);
        }
        Ok(data.clone())
    }

    fn stream_to_writer(
        &self,
        url: &str,
        _max_bytes: u64,
        writer: &mut dyn io::Write,
        stop: StopRef<'_>,
    ) -> Result<u64, SyncError> {
        self.calls.lock().unwrap().push(url.to_string());
        if stop.is_stopped() {
            return Err(SyncError::Cancelled);
        }
        if let Some(err) = self.fail_with {
            return Err(err);
        }
        let data = self.files.get(url).ok_or(SyncError::HttpStatus(404))?;
        let mut written = 0u64;
        for chunk in data.chunks(self.chunk_size.max(1)) {
            if stop.is_stopped() {
                return Err(SyncError::Cancelled);
            }
            writer.write_all(chunk).map_err(|err| match Failure::of_io(&err) {
                Failure::Cancelled => SyncError::Cancelled,
                Failure::ReplyTooLarge | Failure::TooLarge => SyncError::TooLarge,
                fail => SyncError::Io(fail),
            })?;
            written += chunk.len() as u64;
            self.chunks_sent.fetch_add(1, Ordering::Relaxed);
        }
        writer.flush().map_err(|err| SyncError::Io(Failure::of_io(&err)))?;
        Ok(written)
    }
}
