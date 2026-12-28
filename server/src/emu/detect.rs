//! Standalone emulator detection, save paths, and migration rules.

use super::{InstallMode, Plan, SaveRule, StandaloneEmu};
use crate::paths;
use crate::platform::{Media, Title};

/// An installed standalone emulator found on the console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Detected {
    pub emu: StandaloneEmu,
    pub title_id: u64,
    pub media: Media,
}

/// Target emulator form for save path and migration queries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveTarget<'a> {
    RetroArch(&'a str),
    Standalone(StandaloneEmu),
    StandaloneForwarder(StandaloneEmu),
    VirtualConsole,
    Internal,
    Unknown,
}

impl<'a> SaveTarget<'a> {
    pub fn from_mode(mode: InstallMode, core: Option<&'a str>) -> SaveTarget<'a> {
        match mode {
            InstallMode::HomeIcon | InstallMode::SharedCoreIcon | InstallMode::RomFolder => {
                core.map_or(SaveTarget::Unknown, SaveTarget::RetroArch)
            }
            InstallMode::Standalone(emu) => SaveTarget::Standalone(emu),
            InstallMode::Off => SaveTarget::Unknown,
        }
    }

    pub fn from_plan(plan: &'a Plan) -> SaveTarget<'a> {
        SaveTarget::from_mode(plan.mode, plan.core_key())
    }
}

fn matches_entry(title: &Title, id: u64, product: Option<&str>) -> bool {
    let media_ok = title.media != Some(Media::GameCard);
    let product_ok = title.product.is_empty() || product.is_none_or(|expected| title.product == expected);
    media_ok && title.id == id && product_ok
}

/// Identifies the standalone emulator for `title`, if any.
pub fn identify(title: &Title) -> Option<StandaloneEmu> {
    StandaloneEmu::ALL
        .into_iter()
        .find(|emu| emu.verified_ids().iter().any(|&(id, product)| matches_entry(title, id, product)))
}

/// Finds `emu` among installed `titles`, preferring newest ID.
pub fn installed(titles: &[Title], emu: StandaloneEmu) -> Option<Detected> {
    emu.verified_ids().iter().find_map(|&(id, product)| {
        titles.iter().find(|title| matches_entry(title, id, product)).map(|title| Detected {
            emu,
            title_id: title.id,
            media: title.media.unwrap_or(Media::Sd),
        })
    })
}

/// Detects installed standalone emulators in deterministic order.
pub fn detect_standalone(titles: &[Title]) -> Vec<Detected> {
    StandaloneEmu::ALL.into_iter().filter_map(|emu| installed(titles, emu)).collect()
}

/// Default RetroArch per-core save directory on 3DS SD.
fn retroarch_save_dir(core: &str) -> Option<&'static str> {
    match core {
        "gambatte" => Some("/retroarch/cores/savefiles/Gambatte"),
        "gearboy" => Some("/retroarch/cores/savefiles/Gearboy"),
        "tgbdual" => Some("/retroarch/cores/savefiles/TGB Dual"),
        "doublecherrygb" => Some("/retroarch/cores/savefiles/DoubleCherryGB"),
        "mgba" => Some("/retroarch/cores/savefiles/mGBA"),
        "fceumm" => Some("/retroarch/cores/savefiles/FCEUmm"),
        "nestopia" => Some("/retroarch/cores/savefiles/Nestopia"),
        "quicknes" => Some("/retroarch/cores/savefiles/QuickNES"),
        "snes9x2010" => Some("/retroarch/cores/savefiles/Snes9x 2010"),
        "snes9x2005" => Some("/retroarch/cores/savefiles/Snes9x 2005"),
        "snes9x2005_plus" => Some("/retroarch/cores/savefiles/Snes9x 2005 Plus"),
        "snes9x2002" => Some("/retroarch/cores/savefiles/Snes9x 2002"),
        "snes9x" => Some("/retroarch/cores/savefiles/Snes9x"),
        "genesis_plus_gx" => Some("/retroarch/cores/savefiles/Genesis Plus GX"),
        "genesis_plus_gx_wide" => Some("/retroarch/cores/savefiles/Genesis Plus GX Wide"),
        "picodrive" => Some("/retroarch/cores/savefiles/PicoDrive"),
        "smsplus" => Some("/retroarch/cores/savefiles/SMS Plus GX"),
        "gearsystem" => Some("/retroarch/cores/savefiles/Gearsystem"),
        "mednafen_pce_fast" => Some("/retroarch/cores/savefiles/Beetle PCE Fast"),
        "mednafen_vb" => Some("/retroarch/cores/savefiles/Beetle VB"),
        "pcsx_rearmed" => Some("/retroarch/cores/savefiles/PCSX-ReARMed"),
        "mednafen_ngp" => Some("/retroarch/cores/savefiles/Beetle NeoPop"),
        "race" => Some("/retroarch/cores/savefiles/RACE"),
        "mednafen_wswan" => Some("/retroarch/cores/savefiles/Beetle WonderSwan"),
        "prosystem" => Some("/retroarch/cores/savefiles/ProSystem"),
        "pokemini" => Some("/retroarch/cores/savefiles/PokeMini"),
        _ => None,
    }
}

fn apply_save_rule(normalized: &str, stem: &str, rule: SaveRule) -> Option<String> {
    match rule {
        SaveRule::FixedDir { dir, ext } => {
            let file = format!("{stem}.{ext}");
            paths::fits(&file).then(|| paths::join(dir, &file))
        }
        SaveRule::BesideRom { ext } => {
            let file = format!("{stem}.{ext}");
            paths::fits(&file).then(|| paths::join(paths::parent(normalized), &file))
        }
        SaveRule::DynamicFolder { .. } => None,
    }
}

/// Computes the expected save path for `rom_path` and `target`.
pub fn save_path_for(rom_path: &str, target: &SaveTarget<'_>) -> Option<String> {
    let normalized = paths::normalize(rom_path).filter(|path| path != "/")?;
    let name = paths::name(&normalized);
    let stem = paths::stem(name);
    if stem.is_empty() {
        return None;
    }
    match *target {
        SaveTarget::RetroArch(core) => {
            let dir = retroarch_save_dir(core)?;
            let file = format!("{stem}.srm");
            paths::fits(&file).then(|| paths::join(dir, &file))
        }
        SaveTarget::Standalone(StandaloneEmu::VirtuaNes) if paths::has_extension(name, &["fds"]) => None,
        SaveTarget::Standalone(emu) => apply_save_rule(&normalized, stem, emu.save_rule()),
        SaveTarget::StandaloneForwarder(emu) => apply_save_rule(&normalized, stem, emu.forwarder_save_rule()?),
        SaveTarget::VirtualConsole | SaveTarget::Internal | SaveTarget::Unknown => None,
    }
}

/// Byte-identical raw SRAM/RAM compatibility groups.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RawFormat<'a> {
    SnesSram,
    GbSram,
    MgbaSave,
    NesSram,
    RedViperRam,
    GenPlusGxSram,
    RetroArchCore(&'a str),
    StandaloneOnly(StandaloneEmu),
}

fn raw_format<'a>(target: &SaveTarget<'a>) -> Option<RawFormat<'a>> {
    match *target {
        SaveTarget::RetroArch("snes9x2010" | "snes9x2005" | "snes9x2005_plus" | "snes9x2002" | "snes9x")
        | SaveTarget::Standalone(StandaloneEmu::Snes9x3ds) => Some(RawFormat::SnesSram),
        SaveTarget::RetroArch("gambatte" | "gearboy" | "tgbdual" | "doublecherrygb") => Some(RawFormat::GbSram),
        SaveTarget::RetroArch("mgba")
        | SaveTarget::Standalone(StandaloneEmu::Mgba)
        | SaveTarget::StandaloneForwarder(StandaloneEmu::Mgba) => Some(RawFormat::MgbaSave),
        SaveTarget::RetroArch("fceumm" | "nestopia" | "quicknes") => Some(RawFormat::NesSram),
        SaveTarget::Standalone(StandaloneEmu::RedViper) | SaveTarget::StandaloneForwarder(StandaloneEmu::RedViper) => {
            Some(RawFormat::RedViperRam)
        }
        SaveTarget::RetroArch("genesis_plus_gx" | "genesis_plus_gx_wide") => Some(RawFormat::GenPlusGxSram),
        SaveTarget::RetroArch(core) if retroarch_save_dir(core).is_some() => Some(RawFormat::RetroArchCore(core)),
        SaveTarget::Standalone(
            emu @ (StandaloneEmu::TemperPce
            | StandaloneEmu::VirtuaNes
            | StandaloneEmu::PicoDrive3ds
            | StandaloneEmu::GameYob),
        ) => Some(RawFormat::StandaloneOnly(emu)),
        SaveTarget::RetroArch(_)
        | SaveTarget::Standalone(StandaloneEmu::DaedalusX64)
        | SaveTarget::StandaloneForwarder(_)
        | SaveTarget::VirtualConsole
        | SaveTarget::Internal
        | SaveTarget::Unknown => None,
    }
}

fn raw_format_for<'a>(rom_path: &str, target: &SaveTarget<'a>) -> Option<RawFormat<'a>> {
    if matches!(*target, SaveTarget::Standalone(StandaloneEmu::VirtuaNes))
        && paths::has_extension(paths::name(rom_path), &["nes"])
    {
        return Some(RawFormat::NesSram);
    }
    raw_format(target)
}

/// Whether raw saves convert losslessly between `from` and `to`.
pub fn can_migrate_save(from: &SaveTarget<'_>, to: &SaveTarget<'_>) -> bool {
    matches!((raw_format(from), raw_format(to)), (Some(left), Some(right)) if left == right)
}

/// Path-aware save migration check for `rom_path`.
pub fn can_migrate_save_for(rom_path: &str, from: &SaveTarget<'_>, to: &SaveTarget<'_>) -> bool {
    let Some(normalized) = paths::normalize(rom_path).filter(|path| path != "/") else { return false };
    if save_path_for(&normalized, from).is_none() || save_path_for(&normalized, to).is_none() {
        return false;
    }
    matches!(
        (raw_format_for(&normalized, from), raw_format_for(&normalized, to)),
        (Some(left), Some(right)) if left == right
    )
}

#[cfg(test)]
mod tests;
