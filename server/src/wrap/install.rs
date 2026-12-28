//! Streaming on-console wrapper CIA installer and batch core updater.

mod icon;
mod validate;

use std::io::{self, Write};

pub use icon::{ICON_RGB8_BYTES, fallback_icon_rgb8};
use icon::{decode_icon, system_palette};
use validate::{open_batch_kct, validate_cert_chain, verify_code_stoppable};

use super::kct::Kct;
use super::updates::{CoreUpdateBatch, InstalledWrapper};
use super::{banner, cia, is_safe_title_id, process_name, product_code, romfs, smdh};
use crate::failure::Failure;
use crate::platform::{Blocks, FileRead, Fs, InstallMode, InstallSink, Installs, Media, Package};

const CBMD_MIN_BYTES: usize = 0x88;

/// Cancellation predicate shared across read and write adapters.
pub type StopCheck<'a> = &'a (dyn Fn() -> bool + Sync);

/// Inputs for assembling and installing one wrapped game CIA.
pub struct WrapRequest<'a> {
    pub title_id: u64,
    pub rom_path: String,
    pub short_name: String,
    pub long_name: String,
    pub publisher: String,
    pub icon_rgb8: Option<&'a [u8]>,
    pub system_hint: &'a str,
    pub mode: InstallMode,
    pub is_new_3ds: bool,
    pub cert_chain: &'a [u8],
}

/// Summary returned after a wrapper CIA finishes installing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledResult {
    pub title_id: u64,
    pub version: u16,
    pub total_bytes: u64,
    pub ncch_sha256: [u8; 32],
}

/// Result for one wrapper inside a core update batch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameOutcome {
    Updated(InstalledResult),
    Failed(Failure),
    SkippedCancelled,
}

/// Per-title result recorded by a batch core update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameUpdateResult {
    pub title_id: u64,
    pub outcome: GameOutcome,
}

/// Summary of updating every wrapper sharing one core template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchOutcome {
    pub core: String,
    pub target_ver: u16,
    pub template_error: Option<Failure>,
    pub results: Vec<GameUpdateResult>,
}

impl BatchOutcome {
    pub fn updated_count(&self) -> usize {
        self.results.iter().filter(|item| matches!(item.outcome, GameOutcome::Updated(_))).count()
    }

    pub fn failed_count(&self) -> usize {
        self.results
            .iter()
            .filter(|item| matches!(item.outcome, GameOutcome::Failed(fail) if fail != Failure::Cancelled))
            .count()
    }

    pub fn cancelled_count(&self) -> usize {
        self.results
            .iter()
            .filter(|item| {
                matches!(item.outcome, GameOutcome::SkippedCancelled | GameOutcome::Failed(Failure::Cancelled))
            })
            .count()
    }

    #[inline(never)]
    fn uniform(batch: &CoreUpdateBatch, template_error: Option<Failure>, outcome: &GameOutcome) -> BatchOutcome {
        let results = batch
            .games
            .iter()
            .map(|game| GameUpdateResult { title_id: game.title_id, outcome: outcome.clone() })
            .collect();
        BatchOutcome { core: batch.core.clone(), target_ver: batch.target_ver, template_error, results }
    }
}

struct PreparedInstall {
    icon: Box<[u16; smdh::LARGE_PIXELS]>,
    banner: Vec<u8>,
    total_bytes: u64,
}

struct StoppableRead<'a>(&'a mut dyn FileRead, StopCheck<'a>);

impl FileRead for StoppableRead<'_> {
    fn size(&self) -> u64 {
        self.0.size()
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        stop_io(self.1)?;
        self.0.read_at(offset, buffer)
    }
}

struct StoppableWriter<'a>(&'a mut dyn InstallSink, StopCheck<'a>);

impl Write for StoppableWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        stop_io(self.1)?;
        self.0.write(buf)?;
        Ok(buf.len())
    }

    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        stop_io(self.1)?;
        self.0.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        stop_io(self.1)
    }
}

fn io_fail<T>(res: io::Result<T>) -> Result<T, Failure> {
    res.map_err(|err| Failure::of_io(&err))
}

fn stop_io(stop: StopCheck<'_>) -> io::Result<()> {
    // Use ErrorKind::Other so Write::write_all never retries Interrupted.
    if stop() { Err(Failure::Cancelled.io(io::ErrorKind::Other)) } else { Ok(()) }
}

fn ensure(ok: bool, fail: Failure) -> Result<(), Failure> {
    if ok { Ok(()) } else { Err(fail) }
}

fn check_stop(stop: StopCheck<'_>) -> Result<(), Failure> {
    ensure(!stop(), Failure::Cancelled)
}

#[inline(never)]
fn prepare_install(fs: &dyn Fs, kct: &Kct, req: &WrapRequest<'_>) -> Result<PreparedInstall, Failure> {
    ensure(is_safe_title_id(req.title_id), Failure::InvalidTitleId)?;
    ensure(!kct.is_new_3ds_only() || req.is_new_3ds, Failure::NeedsNewConsole)?;
    validate_cert_chain(req.cert_chain)?;
    io_fail(romfs::format_path_txt(&req.rom_path))?;
    ensure(!io_fail(fs.stat(&req.rom_path))?.is_folder, Failure::NotAFile)?;
    let icon = decode_icon(req.icon_rgb8, req.system_hint, &req.short_name)?;
    let (backdrop, _, _) = system_palette(req.system_hint);
    let cia_banner = banner::from_icon(&icon, backdrop);
    let valid_banner = cia_banner.len() >= CBMD_MIN_BYTES
        && cia_banner.len() <= banner::MAX_BANNER_BYTES
        && &cia_banner[..4] == b"CBMD";
    ensure(valid_banner, Failure::InvalidData)?;
    let romfs_img = io_fail(romfs::build_for_game(
        &req.rom_path,
        &kct.meta.core,
        kct.header.core_ver,
        &kct.meta.ra_rev,
        &kct.meta.core_rev,
    ))?;
    let total_bytes = io_fail(cia::total_size(kct, cia_banner.len(), romfs_img.bytes.len(), 0))?;
    Ok(PreparedInstall { icon, banner: cia_banner, total_bytes })
}

#[inline(never)]
fn stream_into_sink(
    kct: &Kct,
    kct_file: &mut dyn FileRead,
    req: &WrapRequest<'_>,
    prep: &PreparedInstall,
    blocks: &mut Blocks,
    stop: StopCheck<'_>,
) -> io::Result<cia::Assembly> {
    let spec = cia::Spec {
        title_id: req.title_id,
        version: kct.header.core_ver,
        process_name: process_name(&kct.meta.core, req.title_id),
        product_code: product_code(&kct.meta.core, req.title_id),
        rom_path: &req.rom_path,
        short_title: &req.short_name,
        long_title: &req.long_name,
        publisher: &req.publisher,
        icon: &prep.icon,
        banner: Some(&prep.banner),
        banner_backdrop: [0, 0, 0],
        exefs_logo: None,
        cert_chain: req.cert_chain,
    };
    let mut reader = StoppableRead(kct_file, stop);
    let mut writer = StoppableWriter(blocks, stop);
    cia::assemble(kct, &mut reader, &spec, &mut writer)
}

#[inline(never)]
fn install_inner(
    fs: &dyn Fs,
    installs: &dyn Installs,
    kct: &Kct,
    kct_file: &mut dyn FileRead,
    request: &WrapRequest<'_>,
    stop: StopCheck<'_>,
    preverify_code: bool,
) -> Result<InstalledResult, Failure> {
    check_stop(stop)?;
    let prep = prepare_install(fs, kct, request)?;
    if preverify_code {
        verify_code_stoppable(kct, kct_file, stop)?;
    }
    check_stop(stop)?;
    io_fail(installs.await_install())?;
    check_stop(stop)?;
    let mut blocks = Box::new(Blocks::new(io_fail(installs.begin_install(
        Package::Cia,
        request.title_id,
        Media::Sd,
        request.mode,
    ))?));
    if stop() {
        blocks.cancel();
        return Err(Failure::Cancelled);
    }
    let streamed = io_fail(stream_into_sink(kct, kct_file, request, &prep, &mut blocks, stop)).and_then(|res| {
        check_stop(stop)?;
        ensure(res.total_bytes == prep.total_bytes, Failure::InvalidData)?;
        Ok(res)
    });
    let cia::Assembly { title_id, version, total_bytes, ncch_sha256, .. } = match streamed {
        Ok(assembly) => assembly,
        Err(failure) => {
            blocks.cancel();
            return Err(if stop() { Failure::Cancelled } else { failure });
        }
    };
    io_fail(blocks.finish())?;
    Ok(InstalledResult { title_id, version, total_bytes, ncch_sha256 })
}

/// Validates inputs and streams one wrapper CIA into title manager.
pub fn install_wrapped(
    fs: &dyn Fs,
    installs: &dyn Installs,
    kct: &Kct,
    kct_file: &mut dyn FileRead,
    request: &WrapRequest<'_>,
    stop: StopCheck<'_>,
) -> Result<InstalledResult, Failure> {
    install_inner(fs, installs, kct, kct_file, request, stop, true)
}

struct BatchEnv<'a> {
    fs: &'a dyn Fs,
    installs: &'a dyn Installs,
    cert_chain: &'a [u8],
    is_new_3ds: bool,
    stop: StopCheck<'a>,
}

#[inline(never)]
fn update_one_game(
    env: &BatchEnv<'_>,
    kct: &Kct,
    kct_file: &mut dyn FileRead,
    game: &InstalledWrapper,
    system_hint: &str,
    results: &mut Vec<GameUpdateResult>,
) -> bool {
    if game.core != kct.meta.core || game.core_ver >= kct.header.core_ver {
        results.push(GameUpdateResult { title_id: game.title_id, outcome: GameOutcome::Failed(Failure::InvalidData) });
        return false;
    }
    let req = WrapRequest {
        title_id: game.title_id,
        rom_path: game.rom_path.clone(),
        short_name: game.short_name.clone(),
        long_name: game.long_name.clone(),
        publisher: game.publisher.clone(),
        icon_rgb8: game.icon_rgb8.as_deref(),
        system_hint,
        mode: InstallMode::Overwrite,
        is_new_3ds: env.is_new_3ds,
        cert_chain: env.cert_chain,
    };
    let (cancelled, outcome) = match install_inner(env.fs, env.installs, kct, kct_file, &req, env.stop, false) {
        Ok(installed) => (false, GameOutcome::Updated(installed)),
        Err(Failure::Cancelled) => (true, GameOutcome::Failed(Failure::Cancelled)),
        Err(failure) => (false, GameOutcome::Failed(failure)),
    };
    results.push(GameUpdateResult { title_id: game.title_id, outcome });
    cancelled
}

/// Updates all wrappers sharing one core template using overwrite mode.
pub fn update_core_batch(
    fs: &dyn Fs,
    installs: &dyn Installs,
    kct_path: &str,
    batch: &CoreUpdateBatch,
    cert_chain: &[u8],
    is_new_3ds: bool,
    stop: StopCheck<'_>,
) -> BatchOutcome {
    if batch.games.is_empty() || stop() {
        return BatchOutcome::uniform(batch, None, &GameOutcome::SkippedCancelled);
    }
    let (kct, mut kct_file) = match open_batch_kct(fs, kct_path, batch, cert_chain, is_new_3ds, stop) {
        Ok(loaded) => loaded,
        Err(Failure::Cancelled) => return BatchOutcome::uniform(batch, None, &GameOutcome::SkippedCancelled),
        Err(failure) => return BatchOutcome::uniform(batch, Some(failure), &GameOutcome::Failed(failure)),
    };
    let env = BatchEnv { fs, installs, cert_chain, is_new_3ds, stop };
    let system_hint = kct.meta.systems.first().map_or(kct.meta.core.as_str(), String::as_str);
    let mut results = Vec::with_capacity(batch.games.len());
    let mut cancelled = false;
    for game in &batch.games {
        if cancelled || stop() {
            cancelled = true;
            results.push(GameUpdateResult { title_id: game.title_id, outcome: GameOutcome::SkippedCancelled });
        } else if update_one_game(&env, &kct, kct_file.as_mut(), game, system_hint, &mut results) {
            cancelled = true;
        }
    }
    BatchOutcome { core: batch.core.clone(), target_ver: batch.target_ver, template_error: None, results }
}

#[cfg(test)]
mod tests;
