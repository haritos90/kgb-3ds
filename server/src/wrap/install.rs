//! Streaming on-console wrapper CIA installer and batch core updater.

mod icon;
mod validate;

use std::io;

pub use icon::{ICON_RGB8_BYTES, fallback_icon_rgb8};
use icon::{decode_icon, system_palette};
pub(crate) use validate::open_manifest_kct;
use validate::{open_batch_kct, validate_cert_chain, verify_code_stoppable};

use super::kct::Kct;
use super::updates::{CoreUpdateBatch, InstalledWrapper};
use super::{banner, cia, is_safe_title_id, process_name, product_code, romfs, smdh};
use crate::failure::Failure;
use crate::platform::{Blocks, FileRead, Fs, InstallMode, InstallSink, Installs, Media, Package};

const CBMD_MIN_BYTES: usize = 0x88;

/// Cancellation predicate shared across read and write adapters.
pub type StopCheck<'a> = &'a (dyn Fn() -> bool + Sync);

/// Byte progress callback `(written, total)` for streaming wrapper installs.
pub type ProgressCheck<'a> = &'a (dyn Fn(u64, u64) + Sync);

/// Per-game callback fired as each batch wrapper finishes.
pub type GameProgressCheck<'a> = &'a (dyn Fn(&GameUpdateResult) + Sync);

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
    #[optimize(size)]
    fn uniform(batch: &CoreUpdateBatch, template_error: Option<Failure>, outcome: &GameOutcome) -> BatchOutcome {
        let results = batch
            .games
            .iter()
            .map(|game| GameUpdateResult { title_id: game.title_id, outcome: outcome.clone() })
            .collect();
        BatchOutcome { core: batch.core.clone(), target_ver: batch.target_ver, template_error, results }
    }
}

/// Direct cancellation and progress callbacks without dynamic dispatch.
pub(crate) trait WrapHooks: Sync {
    fn is_stopped(&self) -> bool;
    fn on_total(&self, _total: u64) {}
    fn on_advance(&self, _delta: u64, _written: u64, _total: u64) {}
}

#[derive(Clone, Copy)]
struct DynHooks<'a> {
    stop: StopCheck<'a>,
    progress: Option<ProgressCheck<'a>>,
}

impl WrapHooks for DynHooks<'_> {
    fn is_stopped(&self) -> bool {
        (self.stop)()
    }

    fn on_total(&self, total: u64) {
        if let Some(on_progress) = self.progress {
            on_progress(0, total);
        }
    }

    fn on_advance(&self, _delta: u64, written: u64, total: u64) {
        if let Some(on_progress) = self.progress {
            on_progress(written, total);
        }
    }
}

struct PreparedInstall {
    icon: Box<[u16; smdh::LARGE_PIXELS]>,
    banner: Vec<u8>,
}

struct StoppableRead<'a, H>(&'a mut dyn FileRead, &'a H);

impl<H: WrapHooks> FileRead for StoppableRead<'_, H> {
    fn size(&self) -> u64 {
        self.0.size()
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        stop_io(self.1)?;
        self.0.read_at(offset, buffer)
    }
}

struct StreamSink<'a, H> {
    blocks: &'a mut Blocks,
    hooks: &'a H,
    written: u64,
    total: u64,
}

impl<H: WrapHooks> cia::ByteSink for StreamSink<'_, H> {
    #[optimize(size)]
    fn write_chunk(&mut self, buf: &[u8]) -> io::Result<()> {
        stop_io(self.hooks)?;
        self.blocks.write(buf)?;
        let delta = buf.len() as u64;
        self.written = self.written.saturating_add(delta);
        self.hooks.on_advance(delta, self.written, self.total);
        Ok(())
    }
}

fn io_fail<T>(res: io::Result<T>) -> Result<T, Failure> {
    res.map_err(|err| Failure::of_io(&err))
}

fn stop_io<H: WrapHooks>(hooks: &H) -> io::Result<()> {
    // Use ErrorKind::Other so streaming never retries Interrupted.
    if hooks.is_stopped() { Err(Failure::Cancelled.io(io::ErrorKind::Other)) } else { Ok(()) }
}

fn ensure(ok: bool, fail: Failure) -> Result<(), Failure> {
    if ok { Ok(()) } else { Err(fail) }
}

fn check_stop<H: WrapHooks>(hooks: &H) -> Result<(), Failure> {
    ensure(!hooks.is_stopped(), Failure::Cancelled)
}

#[inline(never)]
#[optimize(size)]
fn prepare_assets(fs: &dyn Fs, kct: &Kct, req: &WrapRequest<'_>) -> Result<PreparedInstall, Failure> {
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
    Ok(PreparedInstall { icon, banner: cia_banner })
}

#[optimize(size)]
fn make_cia_spec<'a>(kct: &Kct, req: &'a WrapRequest<'a>, assets: &'a PreparedInstall) -> cia::Spec<'a> {
    cia::Spec {
        title_id: req.title_id,
        version: kct.header.core_ver,
        process_name: process_name(&kct.meta.core, req.title_id),
        product_code: product_code(&kct.meta.core, req.title_id),
        rom_path: &req.rom_path,
        short_title: &req.short_name,
        long_title: &req.long_name,
        publisher: &req.publisher,
        icon: &assets.icon,
        banner: Some(&assets.banner),
        banner_backdrop: [0, 0, 0],
        exefs_logo: None,
        cert_chain: req.cert_chain,
    }
}

#[inline(never)]
#[optimize(size)]
fn stream_into_sink<H: WrapHooks>(
    kct: &Kct,
    kct_file: &mut dyn FileRead,
    spec: &cia::Spec<'_>,
    prepared: &cia::Prepared<'_>,
    total_bytes: u64,
    blocks: &mut Blocks,
    hooks: &H,
) -> io::Result<cia::Assembly> {
    let mut reader = StoppableRead(kct_file, hooks);
    let mut sink = StreamSink { blocks, hooks, written: 0, total: total_bytes };
    let res = cia::stream_prepared(kct, &mut reader, spec, prepared, &mut sink)?;
    stop_io(hooks)?;
    Ok(res)
}

/// Batch update inputs shared across wrappers using one template.
pub struct BatchUpdate<'a> {
    pub kct_path: &'a str,
    pub batch: &'a CoreUpdateBatch,
    pub cert_chain: &'a [u8],
    pub is_new_3ds: bool,
}

#[inline(never)]
#[optimize(size)]
pub(crate) fn install_with_hooks<H: WrapHooks>(
    fs: &dyn Fs,
    installs: &dyn Installs,
    kct: &Kct,
    kct_file: &mut dyn FileRead,
    request: &WrapRequest<'_>,
    hooks: &H,
    preverify_code: bool,
) -> Result<InstalledResult, Failure> {
    check_stop(hooks)?;
    let assets = prepare_assets(fs, kct, request)?;
    let spec = make_cia_spec(kct, request, &assets);
    let prepared = io_fail(cia::prepare(kct, &spec))?;
    let total_bytes = cia::header_total(prepared.ncch_bytes);
    hooks.on_total(total_bytes);
    if preverify_code {
        verify_code_stoppable(kct, kct_file, hooks)?;
    }
    check_stop(hooks)?;
    io_fail(installs.await_install())?;
    check_stop(hooks)?;
    let mut blocks = Box::new(Blocks::new(io_fail(installs.begin_install(
        Package::Cia,
        request.title_id,
        Media::Sd,
        request.mode,
    ))?));
    if hooks.is_stopped() {
        blocks.cancel();
        return Err(Failure::Cancelled);
    }
    let streamed = io_fail(stream_into_sink(kct, kct_file, &spec, &prepared, total_bytes, &mut blocks, hooks))
        .and_then(|res| {
            check_stop(hooks)?;
            ensure(res.total_bytes == total_bytes, Failure::InvalidData)?;
            Ok(res)
        });
    let cia::Assembly { title_id, version, total_bytes, ncch_sha256, .. } = match streamed {
        Ok(assembly) => assembly,
        Err(failure) => {
            blocks.cancel();
            return Err(if hooks.is_stopped() { Failure::Cancelled } else { failure });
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
    let hooks = DynHooks { stop, progress: None };
    install_with_hooks(fs, installs, kct, kct_file, request, &hooks, true)
}

/// Streams one wrapper CIA while reporting `(written, total)` bytes.
#[optimize(size)]
pub fn install_wrapped_with_progress(
    fs: &dyn Fs,
    installs: &dyn Installs,
    kct: &Kct,
    kct_file: &mut dyn FileRead,
    request: &WrapRequest<'_>,
    stop: StopCheck<'_>,
    progress: ProgressCheck<'_>,
) -> Result<InstalledResult, Failure> {
    let hooks = DynHooks { stop, progress: Some(progress) };
    install_with_hooks(fs, installs, kct, kct_file, request, &hooks, true)
}

struct BatchEnv<'a> {
    fs: &'a dyn Fs,
    installs: &'a dyn Installs,
    cert_chain: &'a [u8],
    is_new_3ds: bool,
    stop: StopCheck<'a>,
    on_game: Option<GameProgressCheck<'a>>,
}

#[inline(never)]
#[optimize(size)]
fn update_one_game(
    env: &BatchEnv<'_>,
    kct: &Kct,
    kct_file: &mut dyn FileRead,
    game: &InstalledWrapper,
    system_hint: &str,
    results: &mut Vec<GameUpdateResult>,
) -> bool {
    if game.core != kct.meta.core || game.core_ver >= kct.header.core_ver {
        let item = GameUpdateResult { title_id: game.title_id, outcome: GameOutcome::Failed(Failure::InvalidData) };
        if let Some(on_game) = env.on_game {
            on_game(&item);
        }
        results.push(item);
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
    let hooks = DynHooks { stop: env.stop, progress: None };
    let (cancelled, outcome) = match install_with_hooks(env.fs, env.installs, kct, kct_file, &req, &hooks, false) {
        Ok(installed) => (false, GameOutcome::Updated(installed)),
        Err(Failure::Cancelled) => (true, GameOutcome::Failed(Failure::Cancelled)),
        Err(failure) => (false, GameOutcome::Failed(failure)),
    };
    let item = GameUpdateResult { title_id: game.title_id, outcome };
    if let Some(on_game) = env.on_game {
        on_game(&item);
    }
    results.push(item);
    cancelled
}

#[inline(never)]
#[optimize(size)]
fn update_core_batch_inner(env: &BatchEnv<'_>, kct_path: &str, batch: &CoreUpdateBatch) -> BatchOutcome {
    if batch.games.is_empty() || (env.stop)() {
        return BatchOutcome::uniform(batch, None, &GameOutcome::SkippedCancelled);
    }
    let (kct, mut kct_file) = match open_batch_kct(env.fs, kct_path, batch, env.cert_chain, env.is_new_3ds, env.stop) {
        Ok(loaded) => loaded,
        Err(Failure::Cancelled) => return BatchOutcome::uniform(batch, None, &GameOutcome::SkippedCancelled),
        Err(failure) => return BatchOutcome::uniform(batch, Some(failure), &GameOutcome::Failed(failure)),
    };
    let system_hint = kct.meta.systems.first().map_or(kct.meta.core.as_str(), String::as_str);
    let mut results = Vec::with_capacity(batch.games.len());
    let mut cancelled = false;
    for game in &batch.games {
        if cancelled || (env.stop)() {
            cancelled = true;
            results.push(GameUpdateResult { title_id: game.title_id, outcome: GameOutcome::SkippedCancelled });
        } else if update_one_game(env, &kct, kct_file.as_mut(), game, system_hint, &mut results) {
            cancelled = true;
        }
    }
    BatchOutcome { core: batch.core.clone(), target_ver: batch.target_ver, template_error: None, results }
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
    let env = BatchEnv { fs, installs, cert_chain, is_new_3ds, stop, on_game: None };
    update_core_batch_inner(&env, kct_path, batch)
}

/// Updates all wrappers sharing one core, reporting each finished game.
#[optimize(size)]
pub fn update_core_batch_with_progress(
    fs: &dyn Fs,
    installs: &dyn Installs,
    update: &BatchUpdate<'_>,
    stop: StopCheck<'_>,
    on_game: GameProgressCheck<'_>,
) -> BatchOutcome {
    let env = BatchEnv {
        fs,
        installs,
        cert_chain: update.cert_chain,
        is_new_3ds: update.is_new_3ds,
        stop,
        on_game: Some(on_game),
    };
    update_core_batch_inner(&env, update.kct_path, update.batch)
}

#[cfg(test)]
mod tests;
