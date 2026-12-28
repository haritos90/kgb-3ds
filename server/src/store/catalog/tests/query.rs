//! Tests for catalog discovery shelves, ranking joins and search.

use super::super::super::extras::collections::Collections;
use super::super::super::extras::ranks::RanksTable;
use super::super::{
    CatalogView, Query, RetroRow, RetroTable, ShelfId, ShelfKind, StorePlatform, StoreSort, available_shelves,
};

fn row(key: &str, name: &str, region: &str, yr: Option<u16>, is_hack: bool) -> RetroRow {
    RetroRow {
        key: key.into(),
        name: name.into(),
        region: region.into(),
        year: yr,
        publisher: String::new(),
        is_hack,
        product: None,
        box_url: None,
        snap_url: None,
    }
}

fn sample_table() -> RetroTable {
    RetroTable::from_rows(
        "gba",
        vec![
            row("gba-b", "Cobalt Drift", "USA", Some(2004), false),
            row("gba-a", "Amber Ridge", "EUR", Some(2001), false),
            row("gba-c", "Écrelune Quest", "JPN", Some(2005), false),
            row("gba-d", "Lantern Echo", "USA", None, false),
            row("gba-h", "Cobalt Remix", "USA", Some(2007), true),
        ],
    )
}

fn sample_extras_ranks() -> RanksTable {
    let raw = concat!(
        "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\n",
        "GBA-A\t2\t92\t1200\t40\t500\t150\t3\n",
        "gba-b\t1\t92\t4500\t60\t400\t180\t1\n",
        "gba-c\t3\t85\t1200\t30\t700\t210\t0\n",
        "gba-h\t4\t99\t9000\t80\t900\t300\t4\n",
    );
    RanksTable::parse_tsv(raw).unwrap()
}

fn sample_collections() -> Collections {
    let raw = concat!(
        "kgb-collections\t1\n",
        "C\tgba-gems\tgba\thidden_gems\tCobalt Gems\tCurator A\thttps://example.org/gba\t2\n",
        "C\tsnes-top\tsnes\ttop\tSNES Picks\tCurator B\thttps://example.org/snes\t1\n",
        "M\tgba-gems\tHM\tgba-d\tHonorable pick.\n",
        "M\tgba-gems\t2\tgba-a\tSecond pick.\n",
        "M\tgba-gems\t1\tgba-c\tFirst pick.\n",
        "M\tgba-gems\tHM\tgba-b\tEarlier honorable.\n",
        "M\tsnes-top\t1\tsnes-1\tSNES pick.\n",
    );
    Collections::parse_tsv(raw).unwrap()
}

#[test]
fn sort_keys_round_trip_and_joins_expose_discovery_badges() {
    for (sort, key) in [
        (StoreSort::Popular, "popular"),
        (StoreSort::Rating, "rating"),
        (StoreSort::Achievements, "achievements"),
        (StoreSort::Name, "name"),
        (StoreSort::YearNewest, "year_newest"),
        (StoreSort::YearOldest, "year_oldest"),
    ] {
        assert_eq!(sort.key(), key);
        assert_eq!(StoreSort::from_key(key), Some(sort));
    }
    assert_eq!(StoreSort::from_key("unknown"), None);

    let table = sample_table();
    let ranks = sample_extras_ranks();
    let cols = sample_collections();
    let view = CatalogView::build(StorePlatform::Gba, &table, Some(&ranks), cols.all());
    assert_eq!(view.platform(), StorePlatform::Gba);
    assert_eq!(view.len(), 5);

    let amber = view.entry(1).unwrap();
    assert_eq!(amber.pop_rank, Some(2));
    assert_eq!(amber.rating_tenths, Some(92));
    assert_eq!(amber.ra_users, Some(1200));
    assert_eq!(amber.ra_pts, 500);
    assert_eq!(amber.badges_mask, 3);
    assert_eq!(amber.collection_tags, ["gba-gems"]);

    let unranked = view.entry(3).unwrap();
    assert_eq!(unranked.pop_rank, None);
    assert_eq!(unranked.rating_tenths, None);
    assert_eq!(unranked.ra_users, None);
    assert_eq!(unranked.ra_pts, 0);
    assert_eq!(unranked.collection_tags, ["gba-gems"]);
}

#[test]
fn sorting_tie_breakers_and_shelves_are_deterministic_and_keep_collection_slots() {
    let table = sample_table();
    let ranks = sample_extras_ranks();
    let cols = sample_collections();
    let view = CatalogView::build(StorePlatform::Gba, &table, Some(&ranks), cols.all());

    let keys = |query: Query<'_>| -> Vec<&str> {
        view.query_entries(&query).into_iter().map(|entry| entry.key.as_str()).collect()
    };

    // Popular: pop_rank asc, unranked last (hacks excluded by default).
    assert_eq!(keys(Query { sort: StoreSort::Popular, ..Query::default() }), ["gba-b", "gba-a", "gba-c", "gba-d"]);

    // Rating descending, then popularity rank ascending.
    assert_eq!(keys(Query { sort: StoreSort::Rating, ..Query::default() }), ["gba-b", "gba-a", "gba-c", "gba-d"]);

    // Achievement players descending, then points descending.
    assert_eq!(keys(Query { sort: StoreSort::Achievements, ..Query::default() }), ["gba-b", "gba-c", "gba-a", "gba-d"]);

    // Name: accent/case-folded ascending (Amber < Cobalt < Ecrelune < Lantern).
    assert_eq!(keys(Query { sort: StoreSort::Name, ..Query::default() }), ["gba-a", "gba-b", "gba-c", "gba-d"]);

    // Years: newest and oldest both place missing year last.
    assert_eq!(keys(Query { sort: StoreSort::YearNewest, ..Query::default() }), ["gba-c", "gba-b", "gba-a", "gba-d"]);
    assert_eq!(keys(Query { sort: StoreSort::YearOldest, ..Query::default() }), ["gba-a", "gba-b", "gba-c", "gba-d"]);

    // MostPopular / TopRated / Achievements shelves filter out unranked items.
    assert_eq!(keys(Query { shelf: ShelfKind::MostPopular, ..Query::default() }), ["gba-b", "gba-a", "gba-c"]);
    assert_eq!(
        keys(Query { shelf: ShelfKind::TopRated, sort: StoreSort::Rating, ..Query::default() }),
        ["gba-b", "gba-a", "gba-c"]
    );
    assert_eq!(
        keys(Query { shelf: ShelfKind::Achievements, sort: StoreSort::Achievements, ..Query::default() }),
        ["gba-b", "gba-c", "gba-a"]
    );

    // Collection shelf strictly preserves slot_rank 1..=N then HM.
    assert_eq!(
        keys(Query { shelf: ShelfKind::Collection("gba-gems"), sort: StoreSort::Name, ..Query::default() }),
        ["gba-c", "gba-a", "gba-b", "gba-d"]
    );
    assert_eq!(keys(Query { shelf: ShelfKind::Collection("snes-top"), ..Query::default() }), Vec::<&str>::new());
    assert_eq!(keys(Query { shelf: ShelfKind::Collection("missing"), ..Query::default() }), Vec::<&str>::new());

    // Hacks toggle includes modified builds.
    assert_eq!(
        keys(Query { include_hacks: true, sort: StoreSort::Rating, ..Query::default() }),
        ["gba-h", "gba-b", "gba-a", "gba-c", "gba-d"]
    );
}

#[test]
fn search_matches_folded_multi_tokens_across_name_region_year_and_key() {
    let table = sample_table();
    let view = CatalogView::build(StorePlatform::Gba, &table, None, &[]);
    let keys = |query: Query<'_>| -> Vec<&str> {
        view.query_entries(&query).into_iter().map(|entry| entry.key.as_str()).collect()
    };

    // Missing ranks still keep all games.
    assert_eq!(keys(Query { sort: StoreSort::Popular, ..Query::default() }), ["gba-a", "gba-b", "gba-c", "gba-d"]);
    assert_eq!(keys(Query { search: "ecrelune 2005", ..Query::default() }), ["gba-c"]);
    assert_eq!(keys(Query { search: "DRIFT usa", ..Query::default() }), ["gba-b"]);
    assert_eq!(keys(Query { search: "GBA-D", ..Query::default() }), ["gba-d"]);
    assert_eq!(keys(Query { search: "cobalt", include_hacks: true, ..Query::default() }), ["gba-b", "gba-h"]);
    assert_eq!(keys(Query { region: Some("usa"), ..Query::default() }), ["gba-b", "gba-d"]);
    assert_eq!(keys(Query { region: Some("eur"), ..Query::default() }), ["gba-a"]);
    assert_eq!(keys(Query { shelf: ShelfKind::MostPopular, ..Query::default() }), Vec::<&str>::new());
}

#[test]
fn available_shelves_omits_empty_shelves_and_foreign_collections() {
    let cols = sample_collections();
    let extras_ranks = sample_extras_ranks();
    let retro_ranks = RanksTable::parse_tsv(concat!(
        "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n",
        "gba-a\t500\t1200\t40\t500\t1.50\t400\n",
    ))
    .unwrap();

    // Without ranks or collections for PSX, only All is shown.
    let none = available_shelves(StorePlatform::PlayStation, None, cols.all());
    assert_eq!(none.iter().map(|shelf| &shelf.id).collect::<Vec<_>>(), vec![&ShelfId::All]);

    // RetroGamesInfo ranks expose only Achievements.
    let retro = available_shelves(StorePlatform::Gba, Some(&retro_ranks), cols.all());
    assert_eq!(
        retro.iter().map(|shelf| &shelf.id).collect::<Vec<_>>(),
        vec![&ShelfId::All, &ShelfId::Achievements, &ShelfId::Collection("gba-gems".into())]
    );

    // StoreExtras ranks expose all three ranking shelves.
    let full = available_shelves(StorePlatform::Gba, Some(&extras_ranks), cols.all());
    assert_eq!(
        full.iter().map(|shelf| &shelf.id).collect::<Vec<_>>(),
        vec![
            &ShelfId::All,
            &ShelfId::MostPopular,
            &ShelfId::TopRated,
            &ShelfId::Achievements,
            &ShelfId::Collection("gba-gems".into()),
        ]
    );
    assert_eq!(full[4].title, "Cobalt Gems");
    assert_eq!(full[4].count, 4);

    // Loaded view counts exact matches and drops empty shelves.
    let table = sample_table();
    let view = CatalogView::build(StorePlatform::Gba, &table, Some(&retro_ranks), cols.all());
    let loaded = view.available_shelves();
    assert_eq!(
        loaded.iter().map(|shelf| (&shelf.id, shelf.count)).collect::<Vec<_>>(),
        vec![(&ShelfId::All, 5), (&ShelfId::Achievements, 1), (&ShelfId::Collection("gba-gems".into()), 4)]
    );
}
