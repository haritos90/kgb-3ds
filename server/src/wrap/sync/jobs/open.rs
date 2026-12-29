//! Verified core template opening with single-pass cache hits.

use std::io;

use super::super::super::cache_fs::{CoreGuard, default_kct_path, io_fail};
use super::super::super::install::{WrapHooks, open_manifest_kct};
use super::super::super::kct::Kct;
use super::super::super::manifest::CoreEntry;
use super::super::{CoreFetcher, CoreSync, SyncError};
use super::{CoreSource, CoreTemplateSource, TransferHooks};
use crate::card;
use crate::failure::{Failure, Fault};
use crate::platform::{FileRead, Fs};
use crate::state::State;

type OpenedTemplate = (Box<Kct>, Box<dyn FileRead>);

/// Opened verified template paired with its optional cache guard.
pub(super) struct OpenedKct {
    pub(super) kct: Box<Kct>,
    pub(super) file: Box<dyn FileRead>,
    pub(super) _guard: Option<CoreGuard>,
}

/// Checks that `<core_key>.kct` exists as a regular file on SD.
#[inline(never)]
#[optimize(size)]
pub fn cached_kct_path(fs: &dyn Fs, core_key: &str) -> Result<String, Failure> {
    let path = default_kct_path(core_key).map_err(SyncError::failure)?;
    match card::metadata(fs, &path) {
        Ok(Some(meta)) if !meta.is_folder => Ok(path),
        Ok(Some(_)) => Err(Failure::NotAFile),
        Ok(None) => Err(Failure::CoreMissing),
        Err(err) => Err(Failure::of_io(&err)),
    }
}

#[inline(never)]
fn open_verified_kct(fs: &dyn Fs, kct_path: &str, core_key: &str, is_new_3ds: bool) -> Result<OpenedTemplate, Failure> {
    let mut file = fs.open(kct_path).map_err(|err| match err.kind() {
        io::ErrorKind::NotFound => Failure::CoreMissing,
        _ => Failure::of_io(&err),
    })?;
    let kct = Box::new(Kct::read_from(file.as_mut()).map_err(|err| Failure::of_io(&err))?);
    if kct.meta.core != core_key {
        return Err(Failure::InvalidData);
    }
    if kct.is_new_3ds_only() && !is_new_3ds {
        return Err(Failure::NeedsNewConsole);
    }
    Ok((kct, file))
}

#[inline(never)]
#[optimize(size)]
fn try_open_cached<H: WrapHooks>(
    fs: &dyn Fs,
    kct_path: &str,
    entry: &CoreEntry,
    is_new_3ds: bool,
    hooks: &H,
) -> Result<Option<OpenedTemplate>, SyncError> {
    let Some(meta) = io_fail(card::metadata(fs, kct_path))? else {
        return Ok(None);
    };
    if meta.is_folder {
        return Err(SyncError::Io(Failure::NotAFile));
    }
    if meta.size != entry.packed_bytes || entry.packed_bytes == 0 {
        return Ok(None);
    }
    match open_manifest_kct(fs, kct_path, entry, is_new_3ds, hooks) {
        Ok(opened) => Ok(Some(opened)),
        Err(Failure::Cancelled) => Err(SyncError::Cancelled),
        Err(Failure::NeedsNewConsole) => Err(SyncError::NeedsNewConsole),
        Err(Failure::HashMismatch | Failure::InvalidData | Failure::NotFound) => Ok(None),
        Err(fail) => Err(SyncError::Io(fail)),
    }
}

#[inline(never)]
#[optimize(size)]
fn open_from_source(
    fs: &dyn Fs,
    state: &State,
    core_key: &str,
    is_new_3ds: bool,
    src: &CoreSource<'_>,
    hooks: &TransferHooks<'_>,
) -> Result<OpenedKct, Fault> {
    let stop = hooks.stop_ref();
    let map_err = |err: SyncError| err.fault(Some(src.sync.base_url()));
    if stop.is_stopped() {
        return Err(Failure::Cancelled.into());
    }
    let kct_path = src.sync.cache().kct_path(core_key).map_err(map_err)?;
    let entry = src.manifest.core(core_key).ok_or_else(|| map_err(SyncError::CoreMissing))?;
    if !entry.o3ds_ok && !is_new_3ds {
        return Err(map_err(SyncError::NeedsNewConsole));
    }
    let guard = src.sync.cache().acquire_core(core_key, stop).map_err(map_err)?;
    if let Some((kct, file)) = try_open_cached(fs, &kct_path, entry, is_new_3ds, hooks).map_err(map_err)? {
        return Ok(OpenedKct { kct, file, _guard: Some(guard) });
    }
    src.sync
        .download_core_kct_locked(fs, state, src.fetcher, core_key, entry, &kct_path, is_new_3ds, stop)
        .map_err(map_err)?;
    let (kct, file) = open_manifest_kct(fs, &kct_path, entry, is_new_3ds, hooks).map_err(Fault::from)?;
    Ok(OpenedKct { kct, file, _guard: Some(guard) })
}

#[expect(clippy::too_many_arguments, reason = "resolves cached or live core template under job hooks")]
#[inline(never)]
#[optimize(size)]
fn open_live(
    fs: &dyn Fs,
    state: &State,
    core_key: &str,
    is_new_3ds: bool,
    sync: &CoreSync,
    fetcher: &dyn CoreFetcher,
    allow_network: bool,
    hooks: &TransferHooks<'_>,
) -> Result<OpenedKct, Fault> {
    let stop = hooks.stop_ref();
    let map_err = |err: SyncError| err.fault(Some(sync.base_url()));
    if stop.is_stopped() {
        return Err(Failure::Cancelled.into());
    }
    let kct_path = sync.cache().kct_path(core_key).map_err(map_err)?;
    let cached = match sync.cache().load_cached_manifest(fs, sync.pubkey()) {
        Ok(manifest) => manifest,
        Err(SyncError::BadSignature | SyncError::InvalidManifest | SyncError::TooLarge) => None,
        Err(err) => return Err(map_err(err)),
    };
    if let Some(entry) = cached.as_ref().and_then(|manifest| manifest.core(core_key)) {
        if !entry.o3ds_ok && !is_new_3ds {
            if !allow_network {
                return Err(map_err(SyncError::NeedsNewConsole));
            }
        } else {
            let guard = sync.cache().acquire_core(core_key, stop).map_err(map_err)?;
            if let Some((kct, file)) = try_open_cached(fs, &kct_path, entry, is_new_3ds, hooks).map_err(map_err)? {
                return Ok(OpenedKct { kct, file, _guard: Some(guard) });
            }
        }
    }
    if !allow_network {
        return Err(map_err(SyncError::Network(Failure::NoWifi)));
    }
    let manifest = match sync.refresh_manifest_stop(fs, fetcher, stop) {
        Ok(manifest) => manifest,
        Err(err @ (SyncError::Cancelled | SyncError::BadSignature | SyncError::Rollback)) => return Err(map_err(err)),
        Err(err) => match cached {
            Some(manifest) if manifest.core(core_key).is_some() => manifest,
            _ => return Err(map_err(err)),
        },
    };
    let src = CoreSource { sync, manifest: &manifest, fetcher };
    open_from_source(fs, state, core_key, is_new_3ds, &src, hooks)
}

#[inline(never)]
#[optimize(size)]
pub(super) fn open_job_kct(
    fs: &dyn Fs,
    state: &State,
    core_key: &str,
    is_new_3ds: bool,
    source: &CoreTemplateSource<'_>,
    hooks: &TransferHooks<'_>,
) -> Result<OpenedKct, Fault> {
    match source {
        CoreTemplateSource::Manifest(src) => open_from_source(fs, state, core_key, is_new_3ds, src, hooks),
        CoreTemplateSource::Live { sync, fetcher, allow_network } => {
            open_live(fs, state, core_key, is_new_3ds, sync, *fetcher, *allow_network, hooks)
        }
        CoreTemplateSource::LocalCache => {
            let path = cached_kct_path(fs, core_key)?;
            let (kct, file) = open_verified_kct(fs, &path, core_key, is_new_3ds)?;
            Ok(OpenedKct { kct, file, _guard: None })
        }
    }
}
