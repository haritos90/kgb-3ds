//! Verified standalone 3DS emulator definitions and metadata.

use super::Achievements;
use crate::title_id::{self, GAME};

/// Where a title's unique ID sits in its low half.
const UNIQUE_SHIFT: u32 = 8;

const fn title_id_of(unique: u32) -> u64 {
    ((GAME as u64) << 32) | ((unique as u64) << UNIQUE_SHIFT)
}

/// How a standalone emulator receives a game to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LaunchCapability {
    /// Title accepts a ROM path via deliver argument.
    DeliverArg,
    /// Built-in RomFS forwarder launches a bundled ROM directly.
    RomFsForwarder,
    /// Opens its own menu without direct ROM handoff.
    MenuOnly,
}

/// Where a standalone emulator stores battery save files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SaveRule {
    /// Fixed folder using the ROM stem and extension.
    FixedDir { dir: &'static str, ext: &'static str },
    /// Beside the ROM file with this extension.
    BesideRom { ext: &'static str },
    /// Per-game format-dependent files inside this folder.
    DynamicFolder { dir: &'static str },
}

struct Meta {
    key: &'static str,
    ids: &'static [u64],
    verified: &'static [(u64, Option<&'static str>)],
    achievements: Achievements,
    launch: LaunchCapability,
    save_rule: SaveRule,
    forwarder_save_rule: Option<SaveRule>,
}

const META: [Meta; 8] = [
    Meta {
        key: "red_viper",
        ids: &[title_id_of(0xFE7CB)],
        verified: &[(title_id_of(0xFE7CB), Some("CTR-P-R3DD"))],
        achievements: Achievements::None,
        launch: LaunchCapability::RomFsForwarder,
        save_rule: SaveRule::BesideRom { ext: "ram" },
        forwarder_save_rule: Some(SaveRule::FixedDir { dir: "/red-viper/saves", ext: "ram" }),
    },
    Meta {
        key: "snes9x_3ds",
        ids: &[title_id_of(0x3849)],
        verified: &[(title_id_of(0x3849), Some("CTR-P-SNSX"))],
        achievements: Achievements::SoftcoreOnly,
        launch: LaunchCapability::MenuOnly,
        save_rule: SaveRule::FixedDir { dir: "/3ds/snes9x_3ds/saves", ext: "srm" },
        forwarder_save_rule: None,
    },
    Meta {
        key: "temper_pce",
        ids: &[title_id_of(0x384B)],
        verified: &[(title_id_of(0x384B), Some("CTR-P-TPCE"))],
        achievements: Achievements::None,
        launch: LaunchCapability::MenuOnly,
        save_rule: SaveRule::BesideRom { ext: "sav" },
        forwarder_save_rule: None,
    },
    Meta {
        key: "virtua_nes",
        ids: &[title_id_of(0x384A)],
        verified: &[(title_id_of(0x384A), Some("CTR-P-VNES"))],
        achievements: Achievements::None,
        launch: LaunchCapability::MenuOnly,
        save_rule: SaveRule::BesideRom { ext: "sav" },
        forwarder_save_rule: None,
    },
    Meta {
        key: "picodrive_3ds",
        ids: &[title_id_of(0x384C)],
        verified: &[(title_id_of(0x384C), Some("CTR-P-PICO"))],
        achievements: Achievements::None,
        launch: LaunchCapability::MenuOnly,
        save_rule: SaveRule::BesideRom { ext: "sram" },
        forwarder_save_rule: None,
    },
    Meta {
        key: "gameyob",
        ids: &[title_id_of(0xF8003), title_id_of(0x1927)],
        verified: &[(title_id_of(0xF8003), Some("CTR-P-GYOB")), (title_id_of(0x1927), None)],
        achievements: Achievements::None,
        launch: LaunchCapability::MenuOnly,
        save_rule: SaveRule::BesideRom { ext: "sav" },
        forwarder_save_rule: None,
    },
    Meta {
        key: "mgba",
        ids: &[title_id_of(0xD721), title_id_of(0x1A1E)],
        verified: &[(title_id_of(0xD721), Some("CTR-P-MGBA")), (title_id_of(0x1A1E), None)],
        achievements: Achievements::None,
        launch: LaunchCapability::DeliverArg,
        save_rule: SaveRule::BesideRom { ext: "sav" },
        forwarder_save_rule: Some(SaveRule::FixedDir { dir: "/mGBA/forwarders", ext: "sav" }),
    },
    Meta {
        key: "daedalusx64",
        ids: &[title_id_of(0xDAED3)],
        verified: &[(title_id_of(0xDAED3), None)],
        achievements: Achievements::None,
        launch: LaunchCapability::MenuOnly,
        save_rule: SaveRule::DynamicFolder { dir: "/3ds/DaedalusX64/SaveGames" },
        forwarder_save_rule: None,
    },
];

/// Known standalone 3DS emulators with verified console metadata.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StandaloneEmu {
    RedViper,
    /// Updated v2.x fork; legacy v1.30 shares 0x3849 without RA.
    Snes9x3ds,
    TemperPce,
    VirtuaNes,
    PicoDrive3ds,
    GameYob,
    Mgba,
    DaedalusX64,
}

impl StandaloneEmu {
    pub const ALL: [StandaloneEmu; 8] = [
        StandaloneEmu::RedViper,
        StandaloneEmu::Snes9x3ds,
        StandaloneEmu::TemperPce,
        StandaloneEmu::VirtuaNes,
        StandaloneEmu::PicoDrive3ds,
        StandaloneEmu::GameYob,
        StandaloneEmu::Mgba,
        StandaloneEmu::DaedalusX64,
    ];

    fn meta(self) -> &'static Meta {
        &META[self as usize]
    }

    pub fn key(self) -> &'static str {
        self.meta().key
    }

    pub fn parse(text: &str) -> Option<StandaloneEmu> {
        StandaloneEmu::ALL.into_iter().find(|emu| emu.key() == text)
    }

    /// Verified 3DS title IDs, newest preferred first.
    pub fn title_ids(self) -> &'static [u64] {
        self.meta().ids
    }

    /// Primary verified product code when known from source.
    pub fn product_code(self) -> Option<&'static str> {
        self.meta().verified.first().and_then(|(_, code)| *code)
    }

    /// Verified title ID and product code pairs.
    pub fn verified_ids(self) -> &'static [(u64, Option<&'static str>)] {
        self.meta().verified
    }

    pub fn achievements(self) -> Achievements {
        self.meta().achievements
    }

    pub fn launch_capability(self) -> LaunchCapability {
        self.meta().launch
    }

    pub fn supports_romfs_forwarder(self) -> bool {
        self.meta().forwarder_save_rule.is_some()
    }

    /// Save path rule for normal SD ROM launches.
    pub fn save_rule(self) -> SaveRule {
        self.meta().save_rule
    }

    /// Save path rule for built-in RomFS forwarders.
    pub fn forwarder_save_rule(self) -> Option<SaveRule> {
        self.meta().forwarder_save_rule
    }

    /// Dedicated SD ROM folder when separate from `/roms/<sys>`.
    pub fn rom_folder(self) -> Option<&'static str> {
        match self {
            StandaloneEmu::DaedalusX64 => Some("/3ds/DaedalusX64/Roms"),
            _ => None,
        }
    }

    /// Checks whether `id` matches any verified ID of `self`.
    pub fn matches_id(self, id: u64) -> bool {
        title_id::high(id) == GAME && self.title_ids().contains(&id)
    }
}
