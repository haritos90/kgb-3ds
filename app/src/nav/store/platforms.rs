//! Store platform metadata, localized names, and sync wiring.

use std::sync::atomic::{AtomicU32, Ordering};

use server::store::catalog::cache_fs::StoreCacheFs;
use server::store::catalog::sync::{StoreSources, StoreSync};
use server::store::catalog::{ShelfId, ShelfSummary, StorePlatform, StoreSort};
use ui::Label;

use crate::language;

/// Short label for the platform picker and top strip.
#[optimize(size)]
pub fn short_label(platform: StorePlatform) -> Label {
    match platform {
        StorePlatform::ThreeDs => Label::Platform3ds,
        StorePlatform::DsAndDsi => Label::StorePlatformDsDsi,
        StorePlatform::Gba => Label::StorePlatformGba,
        StorePlatform::Gb => Label::StorePlatformGb,
        StorePlatform::Gbc => Label::StorePlatformGbc,
        StorePlatform::Nes => Label::SystemNes,
        StorePlatform::Snes => Label::StorePlatformSnes,
        StorePlatform::MegaDrive => Label::StorePlatformMd,
        StorePlatform::MasterSystem => Label::StorePlatformSms,
        StorePlatform::GameGear => Label::StorePlatformGg,
        StorePlatform::PcEngine => Label::StorePlatformPce,
        StorePlatform::PlayStation => Label::StorePlatformPs1,
        StorePlatform::Arcade => Label::StorePlatformArcade,
        StorePlatform::VirtualBoy => Label::SystemVb,
        StorePlatform::Fds => Label::StorePlatformFds,
        StorePlatform::NeoGeoPocket => Label::StorePlatformNgp,
        StorePlatform::NeoGeoPocketColor => Label::StorePlatformNgpc,
        StorePlatform::WonderSwan => Label::StorePlatformWs,
        StorePlatform::WonderSwanColor => Label::StorePlatformWsc,
        StorePlatform::Atari2600 => Label::StorePlatformA26,
        StorePlatform::Atari7800 => Label::StorePlatformA78,
        StorePlatform::AtariLynx => Label::StorePlatformLynx,
        StorePlatform::Sega32x => Label::StorePlatform32x,
        StorePlatform::SegaCd => Label::StorePlatformSegacd,
        StorePlatform::Sg1000 => Label::StorePlatformSg,
        StorePlatform::N64 => Label::StorePlatformN64,
    }
}

/// Full display label used on retro cards and Details.
#[optimize(size)]
pub fn full_label(platform: StorePlatform) -> Label {
    match platform {
        StorePlatform::ThreeDs => Label::Platform3ds,
        StorePlatform::DsAndDsi => Label::StorePlatformDsDsi,
        StorePlatform::Gba => Label::PlatformGameBoyAdvance,
        StorePlatform::Gb => Label::SystemGb,
        StorePlatform::Gbc => Label::SystemGbc,
        StorePlatform::Nes => Label::SystemNes,
        StorePlatform::Snes => Label::SystemSnes,
        StorePlatform::MegaDrive => Label::SystemMd,
        StorePlatform::MasterSystem => Label::SystemSms,
        StorePlatform::GameGear => Label::SystemGg,
        StorePlatform::PcEngine => Label::SystemPce,
        StorePlatform::PlayStation => Label::StorePlatformPsxFull,
        StorePlatform::Arcade => Label::StorePlatformArcade,
        other => short_label(other),
    }
}

#[optimize(size)]
pub fn short_name(platform: StorePlatform) -> String {
    language::string(short_label(platform))
}

/// Parses a persisted platform wire key.
#[optimize(size)]
pub fn from_key(key: &str) -> Option<StorePlatform> {
    StorePlatform::ALL.into_iter().find(|platform| platform.key() == key)
}

/// Sort options offered in retro View, in order.
pub const RETRO_SORTS: [StoreSort; 5] =
    [StoreSort::Popular, StoreSort::Rating, StoreSort::Achievements, StoreSort::Name, StoreSort::YearNewest];

#[optimize(size)]
pub fn sort_label(sort: StoreSort) -> Label {
    match sort {
        StoreSort::Popular => Label::ViewKeyPopular,
        StoreSort::Rating => Label::ViewKeyRating,
        StoreSort::Achievements => Label::ViewKeyAchievements,
        StoreSort::Name => Label::ViewKeyName,
        StoreSort::YearNewest | StoreSort::YearOldest => Label::ViewKeyYear,
    }
}

/// Whether `sort` orders highest or newest values first.
pub fn is_descending(sort: StoreSort) -> bool {
    !matches!(sort, StoreSort::Name | StoreSort::YearOldest)
}

/// Strip sort note such as "Popular ↓".
#[optimize(size)]
pub fn sort_summary(sort: StoreSort) -> String {
    let way = if is_descending(sort) { Label::ViewOrderDescending } else { Label::ViewOrderAscending };
    let key = if sort == StoreSort::Achievements { Label::ViewShortAchievements } else { sort_label(sort) };
    language::fill(way, &[language::text(key)])
}

/// Display title of a discovery shelf summary.
#[optimize(size)]
pub fn shelf_title(shelf: &ShelfSummary) -> String {
    match &shelf.id {
        ShelfId::All => language::string(Label::ChipAll),
        ShelfId::MostPopular => language::string(Label::ChipPopular),
        ShelfId::TopRated => language::string(Label::ChipTopRated),
        ShelfId::Achievements => language::string(Label::ChipAchievements),
        ShelfId::Collection(_) => shelf.title.clone(),
    }
}

static CATALOG_REFRESH_TURN: AtomicU32 = AtomicU32::new(0);

/// Monotonic turn bumped when signed Store indexes refresh.
pub fn catalog_refresh_turn() -> u32 {
    CATALOG_REFRESH_TURN.load(Ordering::Acquire)
}

/// Advances the signed Store index refresh turn.
pub fn bump_catalog_refresh_turn() {
    CATALOG_REFRESH_TURN.fetch_add(1, Ordering::AcqRel);
}

/// Builds the verified Store catalog sync client.
#[optimize(size)]
pub fn store_sync() -> StoreSync {
    #[cfg(not(test))]
    let sources = StoreSources::production();
    #[cfg(test)]
    let sources = StoreSources::with_keys(
        Some(*crate::tests::updates::extras_signer().pk),
        *crate::tests::updates::retro_signer().pk,
    );
    StoreSync::new(sources, StoreCacheFs::default())
}
