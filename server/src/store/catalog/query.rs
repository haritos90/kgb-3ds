//! Discovery shelves, ranking joins, search and unstable sorting.

mod entry;
mod join;
mod order;

use std::mem::size_of;

use lang::search::Terms;

pub use self::entry::{CatalogEntry, CatalogEntryRef};
use self::join::{JoinedCollection, join_collections};
use self::order::{PackedJoinRank, lookup_rank_for_row, matches_common, matches_shelf, sort_indices};
use super::super::extras::collections::Collection;
use super::super::extras::ranks::{RanksFormat, RanksTable};
use super::{BookmarkKey, Bookmarks, RetroTable, StorePlatform};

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

/// Compact joined platform catalog ready for filtering and ranking.
#[derive(Clone, Debug)]
pub struct CatalogView {
    platform: StorePlatform,
    table: RetroTable,
    ranks: Box<[PackedJoinRank]>,
    collections: Vec<JoinedCollection>,
    tag_pairs: Box<[(u32, u16)]>,
}

impl CatalogView {
    /// Joins `table` with optional `ranks` and `collections`.
    #[optimize(size)]
    pub fn build(
        platform: StorePlatform,
        table: &RetroTable,
        ranks: Option<&RanksTable>,
        collections: &[Collection],
    ) -> CatalogView {
        let slice = ranks.map_or(&[][..], std::slice::from_ref);
        CatalogView::build_multi(platform, table, slice, collections)
    }

    /// Joins `table` with sub-platform `ranks` tables and `collections`.
    #[optimize(size)]
    pub fn build_multi(
        platform: StorePlatform,
        table: &RetroTable,
        ranks: &[RanksTable],
        collections: &[Collection],
    ) -> CatalogView {
        let packed_ranks = build_ranks(table, ranks);
        let (joined, tag_pairs) = join_collections(platform, table, collections);
        CatalogView { platform, table: table.clone(), ranks: packed_ranks, collections: joined, tag_pairs }
    }

    /// Platform this view represents.
    pub fn platform(&self) -> StorePlatform {
        self.platform
    }

    /// Underlying shared compact retro catalog table.
    pub fn table(&self) -> &RetroTable {
        &self.table
    }

    /// Number of joined catalog entries.
    pub fn len(&self) -> usize {
        self.table.len()
    }

    /// Whether this view holds no entries.
    pub fn is_empty(&self) -> bool {
        self.table.is_empty()
    }

    /// Returns one zero-copy joined entry view by index.
    pub fn entry_ref(&self, index: usize) -> Option<CatalogEntryRef<'_>> {
        self.table.row(index).map(|row| CatalogEntryRef::new(self, index, row))
    }

    /// Iterates zero-copy joined entries in table order.
    pub fn iter(&self) -> impl Iterator<Item = CatalogEntryRef<'_>> {
        self.table.iter().enumerate().map(|(index, row)| CatalogEntryRef::new(self, index, row))
    }

    /// Materializes one joined entry by index.
    pub fn entry(&self, index: usize) -> Option<CatalogEntry> {
        self.entry_ref(index).map(CatalogEntryRef::to_owned)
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
                .map(|&idx| idx as usize)
                .filter(|&idx| self.table.row(idx).is_some_and(|row| matches_common(row, query, &terms)))
                .collect();
        }

        let mut matched: Vec<usize> = self
            .table
            .iter()
            .enumerate()
            .filter(|&(idx, row)| matches_shelf(self.rank(idx), query.shelf) && matches_common(row, query, &terms))
            .map(|(idx, _)| idx)
            .collect();
        sort_indices(&self.table, &self.ranks, &mut matched, query.sort);
        matched
    }

    /// Filters, ranks and materializes entries according to `query`.
    pub fn query_entries(&self, query: &Query<'_>) -> Vec<CatalogEntry> {
        self.query(query).into_iter().filter_map(|idx| self.entry(idx)).collect()
    }

    /// Enumerates non-empty default shelves matching this loaded view.
    pub fn available_shelves(&self) -> Vec<ShelfSummary> {
        self.available_shelves_for(false)
    }

    /// Enumerates non-empty shelves matching `include_hacks` in this view.
    #[optimize(size)]
    pub fn available_shelves_for(&self, include_hacks: bool) -> Vec<ShelfSummary> {
        let mut out = Vec::new();
        let mut all_count = 0usize;
        let mut pop_count = 0usize;
        let mut rating_count = 0usize;
        let mut ra_count = 0usize;
        for (idx, row) in self.table.iter().enumerate() {
            if !include_hacks && row.is_hack() {
                continue;
            }
            all_count += 1;
            let rank = self.rank(idx);
            if rank.pop_rank().is_some() {
                pop_count += 1;
            }
            if rank.rating_tenths().is_some() {
                rating_count += 1;
            }
            if rank.has_achievements() {
                ra_count += 1;
            }
        }
        if all_count > 0 {
            out.push(ShelfSummary::built_in(ShelfId::All, all_count));
        }
        if pop_count > 0 {
            out.push(ShelfSummary::built_in(ShelfId::MostPopular, pop_count));
        }
        if rating_count > 0 {
            out.push(ShelfSummary::built_in(ShelfId::TopRated, rating_count));
        }
        if ra_count > 0 {
            out.push(ShelfSummary::built_in(ShelfId::Achievements, ra_count));
        }
        for col in &self.collections {
            let count = col
                .slots
                .iter()
                .filter(|&&idx| self.table.row(idx as usize).is_some_and(|row| include_hacks || !row.is_hack()))
                .count();
            if count > 0 {
                out.push(ShelfSummary {
                    id: ShelfId::Collection(col.id.clone()),
                    title: col.title.clone(),
                    category: col.category.clone(),
                    count,
                });
            }
        }
        out
    }

    /// Counts matching entries across `shelves` and Play later.
    #[inline(never)]
    pub fn count_shelves(
        &self,
        shelves: &[ShelfSummary],
        search: &str,
        include_hacks: bool,
        bookmarks: &Bookmarks,
    ) -> Vec<usize> {
        let is_later =
            |key: &str| BookmarkKey::for_platform(self.platform, key).is_some_and(|bm| bookmarks.contains(&bm));
        if shelves.is_empty() {
            let terms = Terms::of(search);
            let query = Query { search, include_hacks, ..Query::default() };
            let later =
                self.table.iter().filter(|row| matches_common(*row, &query, &terms) && is_later(row.key())).count();
            return vec![0, later];
        }
        let terms = Terms::of(search);
        let query = Query { search, include_hacks, ..Query::default() };
        let mut counts = vec![0usize; shelves.len() + 1];
        let later_slot = shelves.len();
        let mut col_slots: Vec<Option<usize>> = vec![None; self.collections.len()];
        for (slot, shelf) in shelves.iter().enumerate() {
            if let ShelfId::Collection(id) = &shelf.id
                && let Some(pos) = self.collections.iter().position(|col| col.id == *id)
            {
                col_slots[pos] = Some(slot);
            }
        }
        for (idx, row) in self.table.iter().enumerate() {
            if !matches_common(row, &query, &terms) {
                continue;
            }
            let rank = self.rank(idx);
            for (slot, shelf) in shelves.iter().enumerate() {
                if !matches!(shelf.id, ShelfId::Collection(_)) && matches_shelf(rank, shelf.id.as_kind()) {
                    counts[slot] += 1;
                }
            }
            for &(_, col_idx) in self.tag_slice(idx) {
                if let Some(slot) = col_slots.get(usize::from(col_idx)).copied().flatten() {
                    counts[slot] += 1;
                }
            }
            if is_later(row.key()) {
                counts[later_slot] += 1;
            }
        }
        counts
    }

    /// Display title for a joined collection identifier, if present.
    pub fn collection_title(&self, id: &str) -> Option<&str> {
        self.collections.iter().find(|col| col.id == id).map(|col| col.title.as_str())
    }

    /// Heap bytes added by this view beyond its shared table.
    pub fn extra_ram_bytes(&self) -> usize {
        let cols: usize = self
            .collections
            .iter()
            .map(|col| col.id.len() + col.title.len() + col.category.len() + col.slots.len() * size_of::<u32>())
            .sum();
        self.ranks.len() * size_of::<PackedJoinRank>()
            + self.tag_pairs.len() * size_of::<(u32, u16)>()
            + self.collections.len() * size_of::<JoinedCollection>()
            + cols
    }

    fn rank(&self, index: usize) -> PackedJoinRank {
        self.ranks.get(index).copied().unwrap_or_default()
    }

    fn tag_slice(&self, index: usize) -> &[(u32, u16)] {
        let Ok(target) = u32::try_from(index) else {
            return &[];
        };
        let start = self.tag_pairs.partition_point(|&(idx, _)| idx < target);
        let rest = &self.tag_pairs[start..];
        let len = rest.partition_point(|&(idx, _)| idx == target);
        &rest[..len]
    }

    fn collection_id(&self, col_idx: u16) -> &str {
        self.collections[col_idx as usize].id.as_str()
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
        if col.entries.is_empty() || !platform.matches_platform_key(&col.platform) {
            continue;
        }
        if out.iter().any(|existing| matches!(&existing.id, ShelfId::Collection(id) if id == &col.id)) {
            continue;
        }
        out.push(ShelfSummary {
            id: ShelfId::Collection(col.id.clone()),
            title: col.title.clone(),
            category: col.category.clone(),
            count: col.entries.len(),
        });
    }
    out
}

#[optimize(size)]
#[inline(never)]
fn build_ranks(table: &RetroTable, ranks: &[RanksTable]) -> Box<[PackedJoinRank]> {
    if !ranks.iter().any(|rank_table| !rank_table.is_empty()) {
        return Box::default();
    }
    let mut out = Vec::with_capacity(table.len());
    for row in table.iter() {
        let mut merged: Option<PackedJoinRank> = None;
        for rank_table in ranks.iter().filter(|rank_table| !rank_table.is_empty()) {
            if let Some(cur) = merged
                && ((cur.pop_rank().is_some() && cur.rating_tenths().is_some() && cur.has_achievements())
                    || (rank_table.format() == RanksFormat::RetroGamesInfo && cur.has_achievements()))
            {
                continue;
            }
            if let Some(entry) = lookup_rank_for_row(rank_table, row) {
                let packed = PackedJoinRank::from_entry(&entry);
                merged = Some(merged.map_or(packed, |cur| cur.or_fallback(packed)));
            }
        }
        out.push(merged.unwrap_or_default());
    }
    out.into_boxed_slice()
}
