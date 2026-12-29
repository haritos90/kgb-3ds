//! Hardware-aware emulator launch policy and default plans.

pub mod detect;
pub mod install_plan;
pub mod limits;
pub mod prefs;
mod standalone;

use std::borrow::Cow;

pub use self::standalone::{LaunchCapability, SaveRule, StandaloneEmu};

const FDS_BIOS: &[&str] = &["disksys.rom"];
const MEGACD_BIOS: &[&str] = &["bios_CD_U.bin", "bios_CD_E.bin", "bios_CD_J.bin"];

/// Hardware class of the 3DS console.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConsoleModel {
    Old3ds,
    New3ds,
}

impl ConsoleModel {
    /// Selects hardware model from the New 3DS flag.
    pub fn from_is_new(is_new_3ds: bool) -> ConsoleModel {
        if is_new_3ds { ConsoleModel::New3ds } else { ConsoleModel::Old3ds }
    }
}

/// Global installation mode for RetroArch-backed systems.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GlobalDefault {
    #[default]
    HomeIcon,
    SharedCoreIcon,
    RomFolder,
}

impl GlobalDefault {
    pub fn as_str(self) -> &'static str {
        match self {
            GlobalDefault::HomeIcon => "home_icon",
            GlobalDefault::SharedCoreIcon => "shared_core",
            GlobalDefault::RomFolder => "rom_folder",
        }
    }

    pub fn parse(text: &str) -> Option<GlobalDefault> {
        match text {
            "home_icon" => Some(GlobalDefault::HomeIcon),
            "shared_core" => Some(GlobalDefault::SharedCoreIcon),
            "rom_folder" => Some(GlobalDefault::RomFolder),
            _ => None,
        }
    }

    pub fn install_mode(self) -> InstallMode {
        match self {
            GlobalDefault::HomeIcon => InstallMode::HomeIcon,
            GlobalDefault::SharedCoreIcon => InstallMode::SharedCoreIcon,
            GlobalDefault::RomFolder => InstallMode::RomFolder,
        }
    }
}

/// RetroAchievements support level for a launch plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Achievements {
    HardcoreAndSoftcore,
    SoftcoreOnly,
    None,
}

/// Hardware support tier on the target console model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Support {
    Recommended,
    OptInSlowOnOld3ds,
    UnsupportedOnOld3ds,
}

/// Hardware suitability of one RetroArch core on Old 3DS.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Old3dsTier {
    Good,
    Slow,
    NewOnly,
}

/// Old 3DS compatibility tier for RetroArch `core_key`.
pub fn core_old3ds_tier(core_key: &str) -> Old3dsTier {
    match core_key {
        "quicknes" | "picodrive" | "smsplus" | "gearsystem" | "gambatte" | "gearboy" | "tgbdual" | "mgba"
        | "mednafen_ngp" | "race" | "mednafen_wswan" | "stella2014" | "stella" | "prosystem" | "pokemini"
        | "doublecherrygb" | "bluemsx" | "handy" => Old3dsTier::Good,
        "fceumm"
        | "nestopia"
        | "snes9x2005"
        | "snes9x2002"
        | "genesis_plus_gx"
        | "genesis_plus_gx_wide"
        | "mednafen_pce_fast"
        | "mednafen_vb" => Old3dsTier::Slow,
        _ => Old3dsTier::NewOnly,
    }
}

/// Whether RetroArch `core_key` is usable on `model`.
pub fn is_core_allowed(core_key: &str, model: ConsoleModel) -> bool {
    model == ConsoleModel::New3ds || core_old3ds_tier(core_key) != Old3dsTier::NewOnly
}

/// Standalone 3DS emulators offered for `system_key`.
pub fn standalones_for(system_key: &str) -> &'static [StandaloneEmu] {
    match canonical_system_key(system_key) {
        Some("vb") => &[StandaloneEmu::RedViper],
        Some("snes") => &[StandaloneEmu::Snes9x3ds],
        Some("pce") => &[StandaloneEmu::TemperPce],
        Some("nes") => &[StandaloneEmu::VirtuaNes],
        Some("md") => &[StandaloneEmu::PicoDrive3ds],
        Some("gb" | "gbc") => &[StandaloneEmu::GameYob, StandaloneEmu::Mgba],
        Some("n64") => &[StandaloneEmu::DaedalusX64],
        _ => &[],
    }
}

/// How an emulated game is installed and started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum InstallMode {
    HomeIcon,
    SharedCoreIcon,
    RomFolder,
    Standalone(StandaloneEmu),
    Off,
}

/// Resolved launch plan for one system or game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub mode: InstallMode,
    pub core: Option<Cow<'static, str>>,
    pub achievements: Achievements,
    pub support: Support,
    pub required_bios: &'static [&'static str],
}

impl Plan {
    pub fn core_key(&self) -> Option<&str> {
        self.core.as_deref()
    }
}

fn retroarch_plan(
    mode: InstallMode,
    core: &'static str,
    support: Support,
    required_bios: &'static [&'static str],
) -> Plan {
    Plan {
        mode,
        core: Some(Cow::Borrowed(core)),
        achievements: Achievements::HardcoreAndSoftcore,
        support,
        required_bios,
    }
}

fn standalone_plan(emu: StandaloneEmu) -> Plan {
    Plan {
        mode: InstallMode::Standalone(emu),
        core: None,
        achievements: emu.achievements(),
        support: Support::Recommended,
        required_bios: &[],
    }
}

fn unsupported_old_3ds() -> Plan {
    Plan {
        mode: InstallMode::Off,
        core: None,
        achievements: Achievements::None,
        support: Support::UnsupportedOnOld3ds,
        required_bios: &[],
    }
}

/// Canonical lowercase system key for known aliases.
#[optimize(size)]
pub fn canonical_system_key(system_key: &str) -> Option<&'static str> {
    match system_key {
        "vb" => Some("vb"),
        "snes" => Some("snes"),
        "pce" => Some("pce"),
        "gb" => Some("gb"),
        "gbc" => Some("gbc"),
        "nes" => Some("nes"),
        "fds" => Some("fds"),
        "md" => Some("md"),
        "sms" => Some("sms"),
        "gg" => Some("gg"),
        "sg" | "sg1000" => Some("sg"),
        "megacd" => Some("megacd"),
        "32x" => Some("32x"),
        "pico" => Some("pico"),
        "psx" => Some("psx"),
        "n64" => Some("n64"),
        "ngp" => Some("ngp"),
        "ngpc" => Some("ngpc"),
        "ws" => Some("ws"),
        "wsc" => Some("wsc"),
        "a2600" | "a26" => Some("a2600"),
        "a7800" | "a78" => Some("a7800"),
        "lynx" => Some("lynx"),
        "pokemini" | "min" => Some("pokemini"),
        "arcade" | "fbneo" => Some("arcade"),
        _ => None,
    }
}

/// Default RetroArch core when an override omits a core.
#[optimize(size)]
pub fn fallback_retroarch_core(system_key: &str, model: ConsoleModel) -> Option<&'static str> {
    match (canonical_system_key(system_key)?, model) {
        ("vb", _) => Some("mednafen_vb"),
        ("snes", ConsoleModel::New3ds) => Some("snes9x2010"),
        ("snes", ConsoleModel::Old3ds) => Some("snes9x2005"),
        ("pce", _) => Some("mednafen_pce_fast"),
        ("gb" | "gbc", _) => Some("gambatte"),
        ("nes", ConsoleModel::New3ds) | ("fds", _) => Some("fceumm"),
        ("nes", ConsoleModel::Old3ds) => Some("quicknes"),
        ("md" | "sms" | "gg" | "sg" | "megacd", ConsoleModel::New3ds) => Some("genesis_plus_gx"),
        ("sg", ConsoleModel::Old3ds) => Some("gearsystem"),
        ("md" | "sms" | "gg" | "megacd" | "32x" | "pico", _) => Some("picodrive"),
        ("psx", _) => Some("pcsx_rearmed"),
        ("ngp" | "ngpc", _) => Some("mednafen_ngp"),
        ("ws" | "wsc", _) => Some("mednafen_wswan"),
        ("a2600", _) => Some("stella2014"),
        ("a7800", _) => Some("prosystem"),
        ("lynx", _) => Some("handy"),
        ("pokemini", _) => Some("pokemini"),
        ("arcade", _) => Some("fbneo"),
        _ => None,
    }
}

/// Hardware-aware default launch plan for `system_key`.
#[optimize(size)]
pub fn default_plan(system_key: &str, model: ConsoleModel, global: GlobalDefault) -> Option<Plan> {
    let mode = global.install_mode();
    let canonical = canonical_system_key(system_key)?;
    Some(match (canonical, model) {
        ("vb", _) => standalone_plan(StandaloneEmu::RedViper),
        ("snes", ConsoleModel::New3ds) => retroarch_plan(mode, "snes9x2010", Support::Recommended, &[]),
        ("snes", ConsoleModel::Old3ds) => standalone_plan(StandaloneEmu::Snes9x3ds),
        ("pce", ConsoleModel::New3ds) => retroarch_plan(mode, "mednafen_pce_fast", Support::Recommended, &[]),
        ("pce", ConsoleModel::Old3ds) => standalone_plan(StandaloneEmu::TemperPce),
        ("gb" | "gbc", _) => retroarch_plan(mode, "gambatte", Support::Recommended, &[]),
        ("nes", ConsoleModel::New3ds) => retroarch_plan(mode, "fceumm", Support::Recommended, &[]),
        ("nes", ConsoleModel::Old3ds) => retroarch_plan(mode, "quicknes", Support::Recommended, &[]),
        ("fds", _) => retroarch_plan(mode, "fceumm", Support::Recommended, FDS_BIOS),
        ("md" | "sms" | "gg" | "sg", ConsoleModel::New3ds) => {
            retroarch_plan(mode, "genesis_plus_gx", Support::Recommended, &[])
        }
        ("sg", ConsoleModel::Old3ds) => retroarch_plan(mode, "gearsystem", Support::Recommended, &[]),
        ("md" | "sms" | "gg", ConsoleModel::Old3ds) | ("32x", ConsoleModel::New3ds) | ("pico", _) => {
            retroarch_plan(mode, "picodrive", Support::Recommended, &[])
        }
        ("megacd", ConsoleModel::New3ds) => retroarch_plan(mode, "genesis_plus_gx", Support::Recommended, MEGACD_BIOS),
        ("megacd", ConsoleModel::Old3ds) => retroarch_plan(mode, "picodrive", Support::Recommended, MEGACD_BIOS),
        ("32x", ConsoleModel::Old3ds) => retroarch_plan(mode, "picodrive", Support::OptInSlowOnOld3ds, &[]),
        ("psx", ConsoleModel::New3ds) => retroarch_plan(mode, "pcsx_rearmed", Support::Recommended, &[]),
        ("n64", ConsoleModel::New3ds) => standalone_plan(StandaloneEmu::DaedalusX64),
        ("arcade", ConsoleModel::New3ds) => retroarch_plan(InstallMode::RomFolder, "fbneo", Support::Recommended, &[]),
        ("psx" | "n64" | "arcade", ConsoleModel::Old3ds) => unsupported_old_3ds(),
        ("ngp" | "ngpc", _) => retroarch_plan(mode, "mednafen_ngp", Support::Recommended, &[]),
        ("ws" | "wsc", _) => retroarch_plan(mode, "mednafen_wswan", Support::Recommended, &[]),
        ("a2600", _) => retroarch_plan(mode, "stella2014", Support::Recommended, &[]),
        ("a7800", _) => retroarch_plan(mode, "prosystem", Support::Recommended, &[]),
        ("lynx", _) => retroarch_plan(mode, "handy", Support::Recommended, &[]),
        ("pokemini", _) => retroarch_plan(mode, "pokemini", Support::Recommended, &[]),
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
