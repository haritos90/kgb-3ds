//! Multi-platform Store catalog directory and discovery helpers.

pub mod bookmarks;
pub mod query;
pub mod retro;
pub mod shots;
mod url;

pub use bookmarks::{BookmarkError, BookmarkKey, Bookmarks, MAX_BOOKMARKS};
pub use query::{CatalogEntry, CatalogView, Query, ShelfId, ShelfKind, ShelfSummary, StoreSort, available_shelves};
pub use retro::{
    MAX_RETRO_PACKED_BYTES, MAX_RETRO_RAW_BYTES, MAX_RETRO_ROWS, RetroRow, RetroRowRef, RetroTable, ThumbKinds,
};
pub use shots::{
    DescShardTarget, ResolvedShot, RetroMedia, ShotKind, ShotSources, expand_dsdb_url, layout_for_platform_key,
    resolve_desc_shard, resolve_desc_shard_for_key, resolve_shots, sanitize_safe_key,
};

use super::details::ShotLayout;

/// Every gaming platform browsable in the Store catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StorePlatform {
    ThreeDs,
    DsAndDsi,
    Gba,
    Gb,
    Gbc,
    Nes,
    Snes,
    MegaDrive,
    MasterSystem,
    GameGear,
    PcEngine,
    PlayStation,
    Arcade,
    VirtualBoy,
    Fds,
    NeoGeoPocket,
    NeoGeoPocketColor,
    WonderSwan,
    WonderSwanColor,
    Atari2600,
    Atari7800,
    AtariLynx,
    Sega32x,
    SegaCd,
    Sg1000,
    N64,
}

impl StorePlatform {
    /// Primary platforms shown in the top-level directory, in order.
    pub const PRIMARY: [StorePlatform; 13] = [
        StorePlatform::ThreeDs,
        StorePlatform::DsAndDsi,
        StorePlatform::Gba,
        StorePlatform::Gb,
        StorePlatform::Gbc,
        StorePlatform::Nes,
        StorePlatform::Snes,
        StorePlatform::MegaDrive,
        StorePlatform::MasterSystem,
        StorePlatform::GameGear,
        StorePlatform::PcEngine,
        StorePlatform::PlayStation,
        StorePlatform::Arcade,
    ];

    /// Secondary platforms shown under the extra systems menu.
    pub const SECONDARY: [StorePlatform; 13] = [
        StorePlatform::VirtualBoy,
        StorePlatform::Fds,
        StorePlatform::NeoGeoPocket,
        StorePlatform::NeoGeoPocketColor,
        StorePlatform::WonderSwan,
        StorePlatform::WonderSwanColor,
        StorePlatform::Atari2600,
        StorePlatform::Atari7800,
        StorePlatform::AtariLynx,
        StorePlatform::Sega32x,
        StorePlatform::SegaCd,
        StorePlatform::Sg1000,
        StorePlatform::N64,
    ];

    /// All supported platforms: primary systems followed by secondary ones.
    pub const ALL: [StorePlatform; 26] = [
        StorePlatform::ThreeDs,
        StorePlatform::DsAndDsi,
        StorePlatform::Gba,
        StorePlatform::Gb,
        StorePlatform::Gbc,
        StorePlatform::Nes,
        StorePlatform::Snes,
        StorePlatform::MegaDrive,
        StorePlatform::MasterSystem,
        StorePlatform::GameGear,
        StorePlatform::PcEngine,
        StorePlatform::PlayStation,
        StorePlatform::Arcade,
        StorePlatform::VirtualBoy,
        StorePlatform::Fds,
        StorePlatform::NeoGeoPocket,
        StorePlatform::NeoGeoPocketColor,
        StorePlatform::WonderSwan,
        StorePlatform::WonderSwanColor,
        StorePlatform::Atari2600,
        StorePlatform::Atari7800,
        StorePlatform::AtariLynx,
        StorePlatform::Sega32x,
        StorePlatform::SegaCd,
        StorePlatform::Sg1000,
        StorePlatform::N64,
    ];

    /// Canonical wire key for this platform.
    pub const fn key(self) -> &'static str {
        match self {
            StorePlatform::ThreeDs => "3ds",
            StorePlatform::DsAndDsi => "ds",
            StorePlatform::Gba => "gba",
            StorePlatform::Gb => "gb",
            StorePlatform::Gbc => "gbc",
            StorePlatform::Nes => "nes",
            StorePlatform::Snes => "snes",
            StorePlatform::MegaDrive => "md",
            StorePlatform::MasterSystem => "sms",
            StorePlatform::GameGear => "gg",
            StorePlatform::PcEngine => "pce",
            StorePlatform::PlayStation => "psx",
            StorePlatform::Arcade => "arcade",
            StorePlatform::VirtualBoy => "vb",
            StorePlatform::Fds => "fds",
            StorePlatform::NeoGeoPocket => "ngp",
            StorePlatform::NeoGeoPocketColor => "ngpc",
            StorePlatform::WonderSwan => "ws",
            StorePlatform::WonderSwanColor => "wsc",
            StorePlatform::Atari2600 => "a2600",
            StorePlatform::Atari7800 => "a7800",
            StorePlatform::AtariLynx => "lynx",
            StorePlatform::Sega32x => "32x",
            StorePlatform::SegaCd => "megacd",
            StorePlatform::Sg1000 => "sg",
            StorePlatform::N64 => "n64",
        }
    }

    /// Whether this platform appears in the primary directory.
    pub const fn is_primary(self) -> bool {
        matches!(
            self,
            StorePlatform::ThreeDs
                | StorePlatform::DsAndDsi
                | StorePlatform::Gba
                | StorePlatform::Gb
                | StorePlatform::Gbc
                | StorePlatform::Nes
                | StorePlatform::Snes
                | StorePlatform::MegaDrive
                | StorePlatform::MasterSystem
                | StorePlatform::GameGear
                | StorePlatform::PcEngine
                | StorePlatform::PlayStation
                | StorePlatform::Arcade
        )
    }

    /// Whether this platform reads the native KGG5 games index.
    pub const fn uses_native_kgg5(self) -> bool {
        matches!(self, StorePlatform::ThreeDs | StorePlatform::DsAndDsi)
    }

    /// Retro catalog table keys mapped to this platform.
    pub const fn retro_table_keys(self) -> &'static [&'static str] {
        match self {
            StorePlatform::ThreeDs => &[],
            StorePlatform::DsAndDsi => &["nds", "dsi"],
            StorePlatform::Gba => &["gba"],
            StorePlatform::Gb => &["gb"],
            StorePlatform::Gbc => &["gbc"],
            StorePlatform::Nes => &["nes", "fds"],
            StorePlatform::Snes => &["snes"],
            StorePlatform::MegaDrive => &["md"],
            StorePlatform::MasterSystem => &["sms"],
            StorePlatform::GameGear => &["gg"],
            StorePlatform::PcEngine => &["pce"],
            StorePlatform::PlayStation => &["psx"],
            StorePlatform::Arcade => &["arcade", "fbneo"],
            StorePlatform::VirtualBoy => &["vb"],
            StorePlatform::Fds => &["fds"],
            StorePlatform::NeoGeoPocket => &["ngp"],
            StorePlatform::NeoGeoPocketColor => &["ngpc"],
            StorePlatform::WonderSwan => &["ws"],
            StorePlatform::WonderSwanColor => &["wsc"],
            StorePlatform::Atari2600 => &["a2600"],
            StorePlatform::Atari7800 => &["a7800"],
            StorePlatform::AtariLynx => &["lynx"],
            StorePlatform::Sega32x => &["32x"],
            StorePlatform::SegaCd => &["megacd"],
            StorePlatform::Sg1000 => &["sg"],
            StorePlatform::N64 => &["n64"],
        }
    }

    /// Extras description shard platform keys for this platform.
    pub const fn extras_shard_keys(self) -> &'static [&'static str] {
        match self {
            StorePlatform::ThreeDs => &["3ds"],
            _ => self.retro_table_keys(),
        }
    }

    /// Screenshot screen-split provenance for this platform.
    pub const fn shot_layout(self) -> ShotLayout {
        match self {
            StorePlatform::ThreeDs => ShotLayout::Ctr,
            StorePlatform::DsAndDsi => ShotLayout::Ds,
            _ => ShotLayout::Auto,
        }
    }

    /// Whether emulation of this platform requires a New 3DS.
    pub const fn needs_new_3ds(self) -> bool {
        matches!(self, StorePlatform::PlayStation | StorePlatform::Arcade | StorePlatform::Sega32x | StorePlatform::N64)
    }

    /// Looks up a platform by canonical key or known alias.
    pub fn from_key(key: &str) -> Option<StorePlatform> {
        let mut buf = [0u8; 8];
        if key.is_empty() || key.len() > buf.len() || !key.is_ascii() {
            return None;
        }
        for (slot, byte) in buf.iter_mut().zip(key.bytes()) {
            *slot = byte.to_ascii_lowercase();
        }
        let lower = std::str::from_utf8(&buf[..key.len()]).ok()?;
        match lower {
            "3ds" => Some(StorePlatform::ThreeDs),
            "ds" | "nds" | "dsi" => Some(StorePlatform::DsAndDsi),
            "gba" => Some(StorePlatform::Gba),
            "gb" => Some(StorePlatform::Gb),
            "gbc" => Some(StorePlatform::Gbc),
            "nes" => Some(StorePlatform::Nes),
            "snes" => Some(StorePlatform::Snes),
            "md" => Some(StorePlatform::MegaDrive),
            "sms" => Some(StorePlatform::MasterSystem),
            "gg" => Some(StorePlatform::GameGear),
            "pce" => Some(StorePlatform::PcEngine),
            "psx" => Some(StorePlatform::PlayStation),
            "arcade" | "fbneo" => Some(StorePlatform::Arcade),
            "vb" => Some(StorePlatform::VirtualBoy),
            "fds" => Some(StorePlatform::Fds),
            "ngp" => Some(StorePlatform::NeoGeoPocket),
            "ngpc" => Some(StorePlatform::NeoGeoPocketColor),
            "ws" => Some(StorePlatform::WonderSwan),
            "wsc" => Some(StorePlatform::WonderSwanColor),
            "a2600" => Some(StorePlatform::Atari2600),
            "a7800" => Some(StorePlatform::Atari7800),
            "lynx" => Some(StorePlatform::AtariLynx),
            "32x" => Some(StorePlatform::Sega32x),
            "megacd" => Some(StorePlatform::SegaCd),
            "sg" => Some(StorePlatform::Sg1000),
            "n64" => Some(StorePlatform::N64),
            _ => None,
        }
    }

    /// Whether `raw` names this platform or one of its tables.
    pub fn matches_platform_key(self, raw: &str) -> bool {
        raw.eq_ignore_ascii_case(self.key())
            || self.retro_table_keys().iter().any(|table| raw.eq_ignore_ascii_case(table))
            || self.extras_shard_keys().iter().any(|shard| raw.eq_ignore_ascii_case(shard))
    }
}

#[cfg(test)]
mod tests;
