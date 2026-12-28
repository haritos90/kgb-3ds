//! Discovery shelves, ranking joins, search and unstable sorting.

mod order;

use lang::search::Terms;

use self::order::{cmp_ascii_lower, cmp_name, lookup_rank, matches_common, matches_shelf, sort_indices};
use super::super::extras::collections::{Collection, SlotRank};
use super::super::extras::ranks::{RanksFormat, RanksTable};
use super::{RetroRowRef, RetroTable, StorePlatform};

/// Sort order for catalog discovery queries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StoreSort {
    #[default]
    Popular,
    Rating,
    Achievements,
    Name,
    YearNewest,
    YearOldest,
}

impl StoreSort {
    /// Wire key for this sort mode.
    pub const fn key(self) -> &'static str {
        match self {
            StoreSort::Popular => "popular",
            StoreSort::Rating => "rating",
            StoreSort::Achievements => "achievements",
            StoreSort::Name => "name",
            StoreSort::YearNewest => "year_newest",
            StoreSort::YearOldest => "year_oldest",
        }
    }

    /// Parses a sort mode from its wire key.
    pub fn from_key(key: &str) -> Option<StoreSort> {
        match key {
            "popular" => Some(StoreSort::Popular),
            "rating" => Some(StoreSort::Rating),
            "achievements" => Some(StoreSort::Achievements),
            "name" => Some(StoreSort::Name),
            "year_newest" => Some(StoreSort::YearNewest),
            "year_oldest" => Some(StoreSort::YearOldest),
            _ => None,
        }
    }
}

/// Borrowed discovery shelf selector for queries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShelfKind<'a> {
    #[default]
    All,
    MostPopular,
    TopRated,
    Achievements,
    Collection(&'a str),
}

/// Owned discovery shelf identifier for shelf lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShelfId {
    All,
    MostPopular,
    TopRated,
    Achievements,
    Collection(String),
}

impl ShelfId {
    /// Borrows this identifier as a query shelf selector.
    pub fn as_kind(&self) -> ShelfKind<'_> {
        match self {
            ShelfId::All => ShelfKind::All,
            ShelfId::MostPopular => ShelfKind::MostPopular,
            ShelfId::TopRated => ShelfKind::TopRated,
            ShelfId::Achievements => ShelfKind::Achievements,
            ShelfId::Collection(id) => ShelfKind::Collection(id.as_str()),
        }
    }
}

/// One non-empty discovery shelf offered by the UI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShelfSummary {
    pub id: ShelfId,
    pub title: String,
    pub category: String,
    pub count: usize,
}

impl ShelfSummary {
    fn built_in(id: ShelfId, count: usize) -> ShelfSummary {
        ShelfSummary { id, title: String::new(), category: String::new(), count }
    }
}

/// Filter, shelf and sort parameters for one catalog query.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Query<'a> {
    pub search: &'a str,
    pub sort: StoreSort,
    pub shelf: ShelfKind<'a>,
    pub include_hacks: bool,
    pub region: Option<&'a str>,
}

/// One catalog entry joined with optional rank and collection badges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
    pub row_index: usize,
    pub key: String,
    pub name: String,
    pub region: String,
    pub year: Option<u16>,
    pub publisher: String,
    pub is_hack: bool,
    pub product: Option<String>,
    pub pop_rank: Option<u32>,
    pub rating_tenths: Option<u16>,
    pub ra_pts: u32,
    pub ra_users: Option<u32>,
    pub ra_achievements: u16,
    pub badges_mask: u32,
    pub collection_tags: Vec<String>,
}

impl CatalogEntry {
    /// Whether this game exposes any RetroAchievements signal.
    pub fn has_achievements(&self) -> bool {
        self.ra_pts > 0 || self.ra_achievements > 0 || self.ra_users.is_some_and(|users| users > 0)
    }
}

#[derive(Clone, Debug)]
struct JoinedCollection {
    id: String,
    title: String,
    category: String,
    slots: Vec<(SlotRank, usize, usize)>,
}

/// Joined platform catalog ready for fast filtering and ranking.
#[derive(Clone, Debug)]
pub struct CatalogView {
    platform: StorePlatform,
    entries: Vec<CatalogEntry>,
    collections: Vec<JoinedCollection>,
}

impl CatalogView {
    /// Joins `table` with optional `ranks` and `collections`.
    pub fn build(
        platform: StorePlatform,
        table: &RetroTable,
        ranks: Option<&RanksTable>,
        collections: &[Collection],
    ) -> CatalogView {
        let mut entries = Vec::with_capacity(table.len());
        for (idx, row) in table.iter().enumerate() {
            entries.push(build_entry(idx, row, ranks));
        }

        let joined = join_collections(platform, &mut entries, collections);
        CatalogView { platform, entries, collections: joined }
    }

    /// Platform this view represents.
    pub fn platform(&self) -> StorePlatform {
        self.platform
    }

    /// Number of joined catalog entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether this view holds no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// All joined entries in table order.
    pub fn entries(&self) -> &[CatalogEntry] {
        &self.entries
    }

    /// Returns one joined entry by index.
    pub fn entry(&self, index: usize) -> Option<&CatalogEntry> {
        self.entries.get(index)
    }

    /// Filters and ranks entry indices according to `query`.
    pub fn query(&self, query: &Query<'_>) -> Vec<usize> {
        let terms = Terms::of(query.search);
        if let ShelfKind::Collection(id) = query.shelf {
            let Some(col) = self.collections.iter().find(|col| col.id == id) else {
                return Vec::new();
            };
            return col
                .slots
                .iter()
                .map(|(_, _, entry_idx)| *entry_idx)
                .filter(|idx| matches_common(&self.entries[*idx], query, &terms))
                .collect();
        }

        let mut matched: Vec<usize> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| matches_shelf(entry, query.shelf) && matches_common(entry, query, &terms))
            .map(|(idx, _)| idx)
            .collect();
        sort_indices(&self.entries, &mut matched, query.sort);
        matched
    }

    /// Filters and ranks entry references according to `query`.
    pub fn query_entries(&self, query: &Query<'_>) -> Vec<&CatalogEntry> {
        self.query(query).into_iter().filter_map(|idx| self.entries.get(idx)).collect()
    }

    /// Enumerates non-empty shelves matching this loaded view.
    pub fn available_shelves(&self) -> Vec<ShelfSummary> {
        let mut out = Vec::new();
        if !self.entries.is_empty() {
            out.push(ShelfSummary::built_in(ShelfId::All, self.entries.len()));
        }
        let pop_count = self.entries.iter().filter(|entry| entry.pop_rank.is_some()).count();
        if pop_count > 0 {
            out.push(ShelfSummary::built_in(ShelfId::MostPopular, pop_count));
        }
        let rating_count = self.entries.iter().filter(|entry| entry.rating_tenths.is_some()).count();
        if rating_count > 0 {
            out.push(ShelfSummary::built_in(ShelfId::TopRated, rating_count));
        }
        let ra_count = self.entries.iter().filter(|entry| entry.has_achievements()).count();
        if ra_count > 0 {
            out.push(ShelfSummary::built_in(ShelfId::Achievements, ra_count));
        }
        for col in &self.collections {
            if !col.slots.is_empty() {
                out.push(ShelfSummary {
                    id: ShelfId::Collection(col.id.clone()),
                    title: col.title.clone(),
                    category: col.category.clone(),
                    count: col.slots.len(),
                });
            }
        }
        out
    }
}

/// Enumerates non-empty discovery shelves for `platform`.
pub fn available_shelves(
    platform: StorePlatform,
    ranks: Option<&RanksTable>,
    collections: &[Collection],
) -> Vec<ShelfSummary> {
    let mut out = vec![ShelfSummary::built_in(ShelfId::All, 0)];
    if let Some(table) = ranks.filter(|table| !table.is_empty()) {
        let count = table.len();
        if table.format() == RanksFormat::StoreExtras {
            out.push(ShelfSummary::built_in(ShelfId::MostPopular, count));
            out.push(ShelfSummary::built_in(ShelfId::TopRated, count));
        }
        out.push(ShelfSummary::built_in(ShelfId::Achievements, count));
    }
    for col in collections {
        if !col.entries.is_empty() && platform.matches_platform_key(&col.platform) {
            out.push(ShelfSummary {
                id: ShelfId::Collection(col.id.clone()),
                title: col.title.clone(),
                category: col.category.clone(),
                count: col.entries.len(),
            });
        }
    }
    out
}

#[inline(never)]
fn build_entry(row_index: usize, row: RetroRowRef<'_>, ranks: Option<&RanksTable>) -> CatalogEntry {
    let rank = ranks.and_then(|table| lookup_rank(table, row.key()));
    CatalogEntry {
        row_index,
        key: row.key().into(),
        name: row.name().into(),
        region: row.region().into(),
        year: row.year(),
        publisher: row.publisher().into(),
        is_hack: row.is_hack(),
        product: row.product().map(Into::into),
        pop_rank: rank.as_ref().and_then(|found| found.pop_rank),
        rating_tenths: rank.as_ref().and_then(|found| found.critic_score),
        ra_pts: rank.as_ref().map_or(0, |found| found.ra_points),
        ra_users: rank.as_ref().and_then(|found| found.ra_players),
        ra_achievements: rank.as_ref().map_or(0, |found| found.ra_achievements),
        badges_mask: rank.as_ref().map_or(0, |found| found.badges_mask),
        collection_tags: Vec::new(),
    }
}

#[inline(never)]
fn join_collections(
    platform: StorePlatform,
    entries: &mut [CatalogEntry],
    collections: &[Collection],
) -> Vec<JoinedCollection> {
    if collections.is_empty() || entries.is_empty() {
        return Vec::new();
    }
    let mut index: Vec<usize> = (0..entries.len()).collect();
    index.sort_unstable_by(|lhs, rhs| cmp_ascii_lower(&entries[*lhs].key, &entries[*rhs].key));

    let mut joined = Vec::new();
    for col in collections {
        if col.entries.is_empty() || !platform.matches_platform_key(&col.platform) {
            continue;
        }
        let mut slots = Vec::new();
        for (order, member) in col.entries.iter().enumerate() {
            let found = index.binary_search_by(|idx| cmp_ascii_lower(&entries[*idx].key, &member.key));
            if let Ok(pos) = found {
                let entry_idx = index[pos];
                slots.push((member.rank, order, entry_idx));
                entries[entry_idx].collection_tags.push(col.id.clone());
            }
        }
        slots.sort_unstable_by(|lhs, rhs| {
            lhs.0.cmp(&rhs.0).then_with(|| lhs.1.cmp(&rhs.1)).then_with(|| cmp_name(&entries[lhs.2], &entries[rhs.2]))
        });
        joined.push(JoinedCollection {
            id: col.id.clone(),
            title: col.title.clone(),
            category: col.category.clone(),
            slots,
        });
    }
    for entry in entries.iter_mut() {
        if entry.collection_tags.len() > 1 {
            entry.collection_tags.sort_unstable();
            entry.collection_tags.dedup();
        }
    }
    joined
}
