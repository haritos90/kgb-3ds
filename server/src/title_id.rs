//! Title IDs, whose high half tells the kind.

use std::fmt;

use crate::platform::Media;

include!(concat!(env!("OUT_DIR"), "/title_id.rs"));

/// Platforms in the top 16 bits: 3DS, and DSi.
const PLATFORM_CTR: u16 = 0x0004;
const PLATFORM_TWL: u16 = 0x0003;
/// Category bits of DSiWare.
const CATEGORY_TWL: u16 = 0x8000;
/// Category bits kept on NAND: DSiWare, system and Download Play.
const CATEGORY_NAND: u16 = 0x8011;
/// The variation of the system's own applications.
const VARIATION_SYSTEM: u8 = 0x02;
/// The low half's top bits: 2 on New 3DS titles.
const MODEL_SHIFT: u32 = 28;
const MODEL_MASK: u32 = 0xF;
const MODEL_NEW_3DS: u32 = 2;
const HEX_DIGITS: usize = 16;
/// This app's own title.
pub const OWN: u64 = 0x0004_0000_0F3D_5E00;

/// Sixteen upper-case hex digits.
pub fn hex(id: u64) -> impl fmt::Display {
    fmt::from_fn(move |formatter| write!(formatter, "{id:016X}"))
}

/// The ID that sixteen hex digits spell.
pub fn parse(text: &str) -> Option<u64> {
    if text.len() == HEX_DIGITS && text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        u64::from_str_radix(text, 16).ok()
    } else {
        None
    }
}

pub fn high(id: u64) -> u32 {
    (id >> 32) as u32
}

/// Shared by a game, its update and its DLC.
pub fn low(id: u64) -> u32 {
    id as u32
}

/// The title of `id`'s low half under `high`.
pub fn with_high(id: u64, high: u32) -> u64 {
    u64::from(high) << 32 | u64::from(low(id))
}

fn platform(id: u64) -> u16 {
    (id >> 48) as u16
}

fn category(id: u64) -> u16 {
    high(id) as u16
}

/// NAND for DSiWare, system and DLP titles; else SD.
pub fn media_for(id: u64) -> Media {
    let (platform, category) = (platform(id), category(id));
    let is_system_app = category == 0 && id as u8 == VARIATION_SYSTEM;
    let nand =
        platform == PLATFORM_TWL || (platform == PLATFORM_CTR && (category & CATEGORY_NAND != 0 || is_system_app));
    if nand { Media::Nand } else { Media::Sd }
}

pub fn is_dsiware(id: u64) -> bool {
    platform(id) == PLATFORM_CTR && category(id) & CATEGORY_TWL != 0
}

/// SD titles and DSiWare; system titles stay put.
pub fn is_removable(id: u64, media: Media) -> bool {
    media == Media::Sd || high(id) == DSIWARE
}

/// Firmware, modules, applets and system data.
pub fn is_system(id: u64) -> bool {
    media_for(id) == Media::Nand && !is_removable(id, Media::Nand)
}

pub fn is_new_3ds_only(id: u64) -> bool {
    low(id) >> MODEL_SHIFT & MODEL_MASK == MODEL_NEW_3DS
}

/// What a title is, by its ID's high half.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Game,
    Update,
    Dlc,
    DsiWare,
    Other,
}

impl Kind {
    pub fn of(id: u64) -> Kind {
        match high(id) {
            GAME | DEMO => Kind::Game,
            UPDATE => Kind::Update,
            DLC => Kind::Dlc,
            DSIWARE => Kind::DsiWare,
            _ => Kind::Other,
        }
    }
}

/// One part of a family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Game,
    Update,
    Dlc,
}

impl Slot {
    pub const ALL: [Slot; 3] = [Slot::Game, Slot::Update, Slot::Dlc];

    pub(crate) fn of(id: u64) -> Slot {
        match Kind::of(id) {
            Kind::Update => Slot::Update,
            Kind::Dlc => Slot::Dlc,
            _ => Slot::Game,
        }
    }
}

/// Games, and DS-type apps outside the system's own.
pub fn is_launchable(id: u64) -> bool {
    matches!(Kind::of(id), Kind::Game | Kind::DsiWare)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAME_ID: u64 = 0x0004_0000_0005_5D00;

    #[test]
    fn the_apps_own_id_is_the_one_its_package_gets() {
        let description = include_str!("../../app/meta/app.rsf");
        let unique = description.lines().find_map(|line| line.trim().strip_prefix("UniqueId")?.split_once(": 0x"));
        let unique = unique.and_then(|(_, digits)| u32::from_str_radix(digits, 16).ok());
        assert_eq!(unique.map(|unique| with_high(u64::from(unique) << 8, GAME)), Some(OWN));
    }

    #[test]
    fn halves_split_and_join() {
        assert_eq!((high(GAME_ID), low(GAME_ID)), (GAME, 0x0005_5D00));
        assert_eq!(with_high(GAME_ID, UPDATE), 0x0004_000E_0005_5D00);
        assert_eq!(with_high(0x0004_008C_0005_5D00, GAME), GAME_ID);
    }

    #[test]
    fn media_rules() {
        assert_eq!(media_for(GAME_ID), Media::Sd);
        assert_eq!(media_for(0x0004000E00055D00), Media::Sd);
        assert_eq!(media_for(0x0004008C00055D00), Media::Sd);
        assert_eq!(media_for(0x0004001000021000), Media::Nand);
        assert_eq!(media_for(0x00048004484E4741), Media::Nand);
        assert_eq!(media_for(0x0003000448414E41), Media::Nand);
        assert_eq!(media_for(0x0004000000000002), Media::Nand);
        assert!(is_dsiware(0x00048004484E4741) && is_dsiware(0x0004800542383841) && !is_dsiware(GAME_ID));
        assert!(is_new_3ds_only(0x0004000020000000));
        assert!(!is_new_3ds_only(GAME_ID));
    }

    #[test]
    fn games_and_the_users_ds_type_apps_can_be_launched() {
        for launchable in [GAME_ID, 0x0004000200055D00, 0x00048004484E4741] {
            assert!(is_launchable(launchable), "{launchable:016X}");
        }
        for other in
            [0x0004000E00055D00, 0x0004008C00055D00, 0x0004800542383841, 0x0004800F484E4841, 0x0004001000021000]
        {
            assert!(!is_launchable(other), "{other:016X}");
        }
    }

    #[test]
    fn system_titles_are_told_apart() {
        for system in [0x0004001000021000, 0x0004003000008F02, 0x0004013800000002, 0x0004800542383841] {
            assert!(is_system(system), "{system:016X}");
        }
        for user in [GAME_ID, 0x0004000E00055D00, 0x0004008C00055D00, 0x00048004484E4741] {
            assert!(!is_system(user), "{user:016X}");
        }
        assert!(is_removable(0x00048004484E4741, Media::Nand) && !is_removable(0x0004001000021000, Media::Nand));
    }
}
