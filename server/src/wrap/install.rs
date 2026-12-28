//! Streaming on-console wrapper CIA installer and batch core updater.

use std::io::{self, Write};

use super::kct::Kct;
use super::updates::{CoreUpdateBatch, InstalledWrapper, hash_file_exact};
use super::{banner, cia, is_safe_title_id, process_name, product_code, romfs, smdh};
use crate::cci::certs::CHAIN_BYTES;
use crate::failure::Failure;
use crate::platform::{Blocks, FileRead, Fs, InstallMode, InstallSink, Installs, Media, Package};

/// Exact byte length of a 48x48 RGB888 icon image.
pub const ICON_RGB8_BYTES: usize = smdh::LARGE_PIXELS * 3;
const CBMD_MIN_BYTES: usize = 0x88;
const FNV_OFFSET: u32 = 0x811C_9DC5;
const FNV_PRIME: u32 = 0x0100_0193;
type Palette = ([u8; 3], [u8; 3], [u8; 3]);
const DEFAULT_PALETTE: Palette = ([46, 68, 102], [104, 144, 196], [236, 242, 250]);
const SYSTEM_PALETTES: &[(&[&str], Palette)] = &[
    (&["gb", "gbc"], ([42, 88, 62], [94, 166, 112], [228, 244, 224])),
    (&["gba"], ([52, 56, 134], [112, 120, 206], [234, 238, 250])),
    (&["nes", "fds"], ([128, 42, 48], [204, 86, 86], [246, 236, 236])),
    (&["snes", "sfc"], ([78, 56, 126], [146, 118, 204], [242, 238, 250])),
    (&["md", "gen", "sms", "gg"], ([28, 64, 112], [76, 148, 208], [232, 244, 252])),
    (&["pce", "tg16"], ([136, 74, 34], [214, 136, 72], [250, 242, 232])),
    (&["psx", "ps1"], ([40, 86, 98], [92, 166, 178], [234, 246, 248])),
];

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
        self.results.iter().filter(|item| matches!(item.outcome, GameOutcome::Failed(_))).count()
    }
    pub fn cancelled_count(&self) -> usize {
        self.results.iter().filter(|item| matches!(item.outcome, GameOutcome::SkippedCancelled)).count()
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

    fn flush(&mut self) -> io::Result<()> {
        stop_io(self.1)
    }
}

fn io_fail<T>(res: io::Result<T>) -> Result<T, Failure> {
    res.map_err(|err| Failure::of_io(&err))
}

fn stop_io(stop: StopCheck<'_>) -> io::Result<()> {
    if stop() { Err(Failure::Cancelled.io(io::ErrorKind::Interrupted)) } else { Ok(()) }
}

fn ensure(ok: bool, fail: Failure) -> Result<(), Failure> {
    if ok { Ok(()) } else { Err(fail) }
}

fn check_stop(stop: StopCheck<'_>) -> Result<(), Failure> {
    ensure(!stop(), Failure::Cancelled)
}

fn system_palette(system_hint: &str) -> Palette {
    SYSTEM_PALETTES
        .iter()
        .find(|(keys, _)| keys.iter().any(|key| key.eq_ignore_ascii_case(system_hint)))
        .map_or(DEFAULT_PALETTE, |(_, palette)| *palette)
}

/// Builds a deterministic 48x48 RGB888 fallback icon on the heap.
#[inline(never)]
pub fn fallback_icon_rgb8(system_hint: &str, short_name: &str) -> Vec<u8> {
    let (backdrop, border, accent) = system_palette(system_hint);
    let edge = backdrop.map(|channel| channel / 2);
    let mut hash = FNV_OFFSET;
    for byte in system_hint.bytes().chain([0]).chain(short_name.bytes()) {
        hash = (hash ^ u32::from(byte.to_ascii_lowercase())).wrapping_mul(FNV_PRIME);
    }
    // Keep at least two symmetric cells lit.
    let bits = (((hash ^ (hash >> 8) ^ (hash >> 16)) & 0xFF) as u8) | 0x24;
    let side = smdh::LARGE_SIDE;
    let mut rgb = vec![0u8; ICON_RGB8_BYTES];
    for y in 0..side {
        for x in 0..side {
            let in_bar = (7..11).contains(&y) && (8..side - 8).contains(&x);
            let colour = if !(2..side - 2).contains(&x) || !(2..side - 2).contains(&y) {
                edge
            } else if !(4..side - 4).contains(&x) || !(4..side - 4).contains(&y) || in_bar {
                border
            } else if (16..32).contains(&x) && (16..32).contains(&y) {
                let bit = ((y - 16) / 4) * 2 + ((x - 16) / 4).min(3 - (x - 16) / 4);
                if (bits >> bit) & 1 != 0 { accent } else { backdrop }
            } else {
                backdrop
            };
            let dst = (y * side + x) * 3;
            rgb[dst..dst + 3].copy_from_slice(&colour);
        }
    }
    rgb
}

#[inline(never)]
fn decode_icon(
    icon_rgb8: Option<&[u8]>,
    system_hint: &str,
    short_name: &str,
) -> Result<Box<[u16; smdh::LARGE_PIXELS]>, Failure> {
    let generated = icon_rgb8.is_none().then(|| fallback_icon_rgb8(system_hint, short_name));
    let rgb = icon_rgb8.or(generated.as_deref()).unwrap_or_default();
    ensure(rgb.len() == ICON_RGB8_BYTES, Failure::InvalidRequest)?;
    let mut pixels = vec![0u16; smdh::LARGE_PIXELS];
    for (dst, px) in pixels.iter_mut().zip(rgb.as_chunks::<3>().0) {
        *dst = ((u16::from(px[0]) >> 3) << 11) | ((u16::from(px[1]) >> 2) << 5) | (u16::from(px[2]) >> 3);
    }
    pixels.into_boxed_slice().try_into().map_err(|_| Failure::InvalidRequest)
}

#[inline(never)]
fn prepare_install(fs: &dyn Fs, kct: &Kct, req: &WrapRequest<'_>) -> Result<PreparedInstall, Failure> {
    ensure(is_safe_title_id(req.title_id), Failure::InvalidTitleId)?;
    ensure(!kct.is_new_3ds_only() || req.is_new_3ds, Failure::NeedsNewConsole)?;
    ensure(req.cert_chain.len() == CHAIN_BYTES, Failure::CertificatesMissing)?;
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

/// Validates inputs and streams one wrapper CIA into title manager.
#[inline(never)]
pub fn install_wrapped(
    fs: &dyn Fs,
    installs: &dyn Installs,
    kct: &Kct,
    kct_file: &mut dyn FileRead,
    request: &WrapRequest<'_>,
    stop: StopCheck<'_>,
) -> Result<InstalledResult, Failure> {
    check_stop(stop)?;
    let prep = prepare_install(fs, kct, request)?;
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

struct BatchEnv<'a> {
    fs: &'a dyn Fs,
    installs: &'a dyn Installs,
    cert_chain: &'a [u8],
    is_new_3ds: bool,
    stop: StopCheck<'a>,
}

#[inline(never)]
fn read_kct_boxed(file: &mut dyn FileRead) -> Result<Box<Kct>, Failure> {
    Kct::read_from(file).map(Box::new).map_err(|err| Failure::of_io(&err))
}

#[inline(never)]
fn open_batch_kct(
    env: &BatchEnv<'_>,
    kct_path: &str,
    batch: &CoreUpdateBatch,
) -> Result<(Box<Kct>, Box<dyn FileRead>), Failure> {
    check_stop(env.stop)?;
    ensure(env.cert_chain.len() == CHAIN_BYTES, Failure::CertificatesMissing)?;
    ensure(!io_fail(env.fs.stat(kct_path))?.is_folder, Failure::NotAFile)?;
    let mut file = io_fail(env.fs.open(kct_path))?;
    let kct = read_kct_boxed(file.as_mut())?;
    ensure(kct.meta.core == batch.core && kct.header.core_ver == batch.target_ver, Failure::InvalidData)?;
    ensure(!kct.is_new_3ds_only() || env.is_new_3ds, Failure::NeedsNewConsole)?;
    ensure(hash_file_exact(file.as_mut(), batch.packed_bytes, &batch.kct_sha256, env.stop)?, Failure::HashMismatch)?;
    Ok((kct, file))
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
    let (cancelled, outcome) = match install_wrapped(env.fs, env.installs, kct, kct_file, &req, env.stop) {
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
    let env = BatchEnv { fs, installs, cert_chain, is_new_3ds, stop };
    let (kct, mut kct_file) = match open_batch_kct(&env, kct_path, batch) {
        Ok(loaded) => loaded,
        Err(Failure::Cancelled) => return BatchOutcome::uniform(batch, None, &GameOutcome::SkippedCancelled),
        Err(failure) => return BatchOutcome::uniform(batch, Some(failure), &GameOutcome::Failed(failure)),
    };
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
