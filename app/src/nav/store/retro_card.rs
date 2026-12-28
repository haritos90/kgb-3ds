//! Retro catalog rows, bottom cards, and Details fact groups.

use server::store::catalog::{
    BookmarkKey, Bookmarks, CatalogEntryRef, CatalogView, Query, ShelfKind, ShelfSummary, StorePlatform, StoreSort,
};
use server::store::extras::collections::{Collection, SlotRank};
use ui::Label;
use ui::model::{FactGroup, GameDetail, Pair, Standing, StoreRow};

use super::platforms;
use crate::language;
use crate::nav::fact_page::group;

/// Formats a tenths critic score (0..=100) such as "8.7".
#[optimize(size)]
fn rating_text(tenths: Option<u16>) -> String {
    match tenths {
        Some(score) if score > 0 => language::locale().marks.number(f64::from(score) / 10.0, 1),
        _ => String::new(),
    }
}

#[optimize(size)]
fn pop_text(rank: Option<u32>) -> String {
    match rank {
        Some(rank) if rank > 0 => language::fill(Label::StorePopRank, &[&language::count(u64::from(rank))]),
        _ => String::new(),
    }
}

#[optimize(size)]
fn ra_count_text(count: u16) -> String {
    if count == 0 { String::new() } else { language::fill(Label::StoreRaCount, &[&language::count(u64::from(count))]) }
}

/// One top-screen row for a retro catalog game.
#[optimize(size)]
pub fn row(entry: CatalogEntryRef<'_>, sort: StoreSort, is_bookmarked: bool) -> StoreRow {
    let standing = if is_bookmarked { Standing::Listed } else { Standing::Absent };
    let platform = if entry.has_achievements() { language::string(Label::StoreRaBadge) } else { String::new() };
    let (detail, is_starred) = row_fact(entry, sort);
    StoreRow {
        name: entry.name().to_string(),
        standing,
        detail,
        is_starred,
        region: entry.region().to_string(),
        platform,
        ..StoreRow::default()
    }
}

#[optimize(size)]
fn row_fact(entry: CatalogEntryRef<'_>, sort: StoreSort) -> (String, bool) {
    let pop = || pop_text(entry.pop_rank());
    let rating = || rating_text(entry.rating_tenths());
    let fallback = || {
        let rank = pop();
        if !rank.is_empty() {
            return (rank, false);
        }
        let score = rating();
        if !score.is_empty() {
            return (score, true);
        }
        (entry.publisher().to_string(), false)
    };
    match sort {
        StoreSort::Rating => {
            let score = rating();
            if score.is_empty() { fallback() } else { (score, true) }
        }
        StoreSort::Popular | StoreSort::Name => fallback(),
        StoreSort::Achievements => {
            let ra = ra_count_text(entry.ra_achievements());
            if ra.is_empty() { fallback() } else { (ra, false) }
        }
        StoreSort::YearNewest | StoreSort::YearOldest => match entry.year() {
            Some(year) if year > 0 => (year.to_string(), false),
            _ => fallback(),
        },
    }
}

/// Bottom-screen discovery card for a retro catalog game.
#[optimize(size)]
pub fn detail(
    entry: CatalogEntryRef<'_>,
    platform: StorePlatform,
    view: &CatalogView,
    active_collection: Option<&str>,
    is_bookmarked: bool,
    is_old_3ds: bool,
) -> GameDetail {
    let mut tags = Vec::new();
    if entry.has_achievements() {
        tags.push(language::string(Label::StoreRaBadge));
    }
    if is_old_3ds && platform.needs_new_3ds() {
        tags.push(language::string(Label::StoreNew3dsHint));
    }
    let collection = active_collection
        .and_then(|id| view.collection_title(id))
        .or_else(|| entry.collection_tags().next().and_then(|id| view.collection_title(id)))
        .unwrap_or_default()
        .to_string();
    let product = if entry.ra_achievements() > 0 {
        ra_count_text(entry.ra_achievements())
    } else {
        entry.code().unwrap_or_default().to_string()
    };
    GameDetail {
        name: entry.name().to_string(),
        publisher: entry.publisher().to_string(),
        kind: pop_text(entry.pop_rank()),
        platform: language::string(platforms::full_label(platform)),
        tags,
        region: entry.region().to_string(),
        product,
        day: entry.year().map_or_default(|year| year.to_string()),
        languages: String::new(),
        standing: if is_bookmarked { Standing::Listed } else { Standing::Absent },
        title_id: String::new(),
        added: String::new(),
        rating: rating_text(entry.rating_tenths()),
        collection,
    }
}

#[optimize(size)]
fn fact(label: Label, value: String) -> Option<Pair> {
    (!value.is_empty()).then(|| Pair::new(language::string(label), value))
}

/// Details fact groups for a retro catalog game.
#[optimize(size)]
pub fn groups(
    entry: CatalogEntryRef<'_>,
    platform: StorePlatform,
    collections: &[Collection],
    is_bookmarked: bool,
    is_old_3ds: bool,
    about_lines: Option<Vec<String>>,
) -> Vec<FactGroup> {
    let mut platform_text = language::string(platforms::full_label(platform));
    if is_old_3ds && platform.needs_new_3ds() {
        platform_text = language::fill(Label::DetailPair, &[&platform_text, language::text(Label::StoreNew3dsHint)]);
    }
    let ra = if entry.ra_achievements() > 0 {
        language::fill(
            Label::StoreRaSummary,
            &[&language::count(u64::from(entry.ra_achievements())), &language::count(u64::from(entry.ra_pts()))],
        )
    } else {
        String::new()
    };
    let players = entry.ra_users().map_or_default(|users| language::count(u64::from(users)));
    let year = entry.year().map_or_default(|year| year.to_string());
    let game_facts: Vec<Pair> = [
        fact(Label::FactPublisher, entry.publisher().to_string()),
        fact(Label::FactPlatform, platform_text),
        fact(Label::FactYear, year),
        fact(Label::FactRegion, entry.region().to_string()),
        fact(Label::FactPopularity, pop_text(entry.pop_rank())),
        fact(Label::FactRating, rating_text(entry.rating_tenths())),
        fact(Label::FactAchievements, ra),
        fact(Label::FactPlayers, players),
    ]
    .into_iter()
    .flatten()
    .collect();

    let mut all = vec![group(Label::GroupGame, game_facts)];

    if let Some(lines) = about_lines {
        all.push(FactGroup { lines, ..group(Label::GroupAbout, Vec::new()) });
    }

    let col_facts = collection_facts(entry.key(), platform, collections);
    if !col_facts.is_empty() {
        all.push(group(Label::GroupCollections, col_facts));
    }

    let standing = if is_bookmarked { Standing::Listed } else { Standing::Absent };
    let here = vec![Pair::new(language::string(Label::FactStatus), language::string(standing.label()))];
    all.push(group(Label::GroupHere, here));
    all
}

#[optimize(size)]
fn collection_facts(game_key: &str, platform: StorePlatform, collections: &[Collection]) -> Vec<Pair> {
    let mut facts = Vec::new();
    for col in collections {
        if col.platform != platform.key() && !platform.retro_table_keys().iter().any(|key| *key == col.platform) {
            continue;
        }
        let Some(member) = col.entries.iter().find(|entry| entry.key.eq_ignore_ascii_case(game_key)) else {
            continue;
        };
        let value = match (member.rank, member.note.is_empty()) {
            (SlotRank::Rank(rank), false) => {
                language::fill(Label::StoreCollectionRank, &[&rank.to_string(), &member.note])
            }
            (SlotRank::Rank(rank), true) => language::fill(Label::StoreCollectionPlace, &[&rank.to_string()]),
            (SlotRank::HonorableMention, false) => member.note.clone(),
            (SlotRank::HonorableMention, true) => language::string(Label::StoreCollectionHm),
        };
        facts.push(Pair::new(col.title.clone(), value));
        if !col.creator.is_empty() {
            facts.push(Pair::new(
                language::string(Label::FactNote),
                language::fill(Label::StoreCollectionBy, &[&col.creator]),
            ));
        }
    }
    facts
}

/// Dynamic shelf labels in chip order, ending with Play later.
#[optimize(size)]
pub fn shelf_names(shelves: &[ShelfSummary]) -> Vec<String> {
    if shelves.is_empty() {
        return vec![language::string(Label::ChipAll), language::string(Label::ChipPlayLater)];
    }
    let mut out = Vec::with_capacity(shelves.len() + 1);
    for shelf in shelves {
        out.push(platforms::shelf_title(shelf));
    }
    out.push(language::string(Label::ChipPlayLater));
    out
}

/// Per-shelf counts matching `shelf_names`, respecting active search.
#[optimize(size)]
pub fn shelf_counts(
    view: &CatalogView,
    shelves: &[ShelfSummary],
    search: &str,
    sort: StoreSort,
    bookmarks: &Bookmarks,
    later_count: usize,
) -> Vec<usize> {
    if search.is_empty() {
        let mut out = Vec::with_capacity(shelves.len() + 1);
        for shelf in shelves {
            out.push(shelf.count);
        }
        out.push(later_count);
        return out;
    }
    let platform = view.platform();
    let mut counts = Vec::with_capacity(shelves.len() + 1);
    for shelf in shelves {
        let query = Query { search, sort, shelf: shelf.id.as_kind(), include_hacks: false, region: None };
        counts.push(view.query(&query).len());
    }
    let all_q = Query { search, sort, shelf: ShelfKind::All, include_hacks: false, region: None };
    let later = view
        .query(&all_q)
        .into_iter()
        .filter(|&idx| {
            view.entry_ref(idx)
                .and_then(|entry| BookmarkKey::for_platform(platform, entry.key()))
                .is_some_and(|key| bookmarks.contains(&key))
        })
        .count();
    counts.push(later);
    counts
}
