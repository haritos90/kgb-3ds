//! Tests for catalog discovery shelves, ranking joins and search.

use super::super::super::extras::collections::Collections;
use super::super::super::extras::ranks::RanksTable;
use super::super::{
    CatalogView, Query, RetroRow, RetroTable, ShelfId, ShelfKind, StorePlatform, StoreSort, available_shelves,
};

fn row(key: &str, name: &str, region: &str, yr: Option<u16>, is_hack: bool) -> RetroRow {
    RetroRow { key: key.into(), name: name.into(), region: region.into(), year: yr, is_hack, ..RetroRow::default() }
}

fn sample_table() -> RetroTable {
    RetroTable::from_rows(
        "gba",
        &[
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

    let amber_ref = view.entry_ref(1).unwrap();
    assert_eq!(amber_ref.key(), "gba-a");
    assert_eq!(amber_ref.pop_rank(), Some(2));
    assert_eq!(amber_ref.collection_tags().collect::<Vec<_>>(), ["gba-gems"]);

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

    let keys =
        |query: Query<'_>| -> Vec<String> { view.query_entries(&query).into_iter().map(|entry| entry.key).collect() };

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
    assert_eq!(view.extra_ram_bytes(), 0);
    let keys =
        |query: Query<'_>| -> Vec<String> { view.query_entries(&query).into_iter().map(|entry| entry.key).collect() };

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

    // Loaded view counts official matches by default.
    let table = sample_table();
    let view = CatalogView::build(StorePlatform::Gba, &table, Some(&retro_ranks), cols.all());
    let loaded = view.available_shelves();
    assert_eq!(
        loaded.iter().map(|shelf| (&shelf.id, shelf.count)).collect::<Vec<_>>(),
        vec![(&ShelfId::All, 4), (&ShelfId::Achievements, 1), (&ShelfId::Collection("gba-gems".into()), 4)]
    );
}

#[test]
fn multiword_regions_search_fields_case_joins_and_code_crc_size_work() {
    use super::super::super::extras::collections::{Collection, CollectionEntry, SlotRank};

    // Multi-word region filtering and publisher/product/code search.
    let table = RetroTable::from_rows(
        "sg1000",
        &[RetroRow {
            key: "01932df9".into(),
            name: "Amber Voyage".into(),
            region: "Japan,Europe,Australia,New Zealand".into(),
            year: Some(1983),
            publisher: "Harbor Soft".into(),
            product: Some("SG-1000".into()),
            code: Some("AMBR".into()),
            size: Some(32_768),
            ..RetroRow::default()
        }],
    );
    let view = CatalogView::build(StorePlatform::Sg1000, &table, None, &[]);
    assert_eq!(view.query(&Query { region: Some("New Zealand"), ..Query::default() }), vec![0]);
    assert!(view.query(&Query { region: Some("New"), ..Query::default() }).is_empty());
    assert_eq!(view.query(&Query { search: "Harbor Soft", ..Query::default() }), vec![0]);
    assert_eq!(view.query(&Query { search: "SG-1000", ..Query::default() }), vec![0]);
    assert_eq!(view.query(&Query { search: "ambr", ..Query::default() }), vec![0]);

    // Case-duplicate collection entries deduplicate to the top slot.
    let cols = Collections::parse_tsv(concat!(
        "kgb-collections\t1\n",
        "C\tsg-dup\tsg1000\ttop\tDup Case\tCurator\thttps://example.org/c\t1\n",
        "M\tsg-dup\t1\t01932df9\tFirst\n",
        "M\tsg-dup\tHM\t01932DF9\tDuplicate case\n",
        "C\tsg-alt\tsg1000\thidden_gems\tAlt Keys\tCurator\thttps://example.org/a\t2\n",
        "M\tsg-alt\t1\t01932df9:32768\tBy crc and size\n",
        "M\tsg-alt\t2\tAMBR\tBy four-char code\n",
    ))
    .unwrap();
    let v_cols = CatalogView::build(StorePlatform::Sg1000, &table, None, cols.all());
    assert_eq!(v_cols.query(&Query { shelf: ShelfKind::Collection("sg-dup"), ..Query::default() }), vec![0]);
    assert_eq!(v_cols.query(&Query { shelf: ShelfKind::Collection("sg-alt"), ..Query::default() }), vec![0]);

    // Mixed-case PSX multi-disc rank key matches cleanly.
    let ranks = RanksTable::parse_tsv(concat!(
        "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n",
        "SLES-01234-d2\t5001\t1000\t20\t200\t1.50\t500\n",
    ))
    .unwrap();
    let psx = RetroTable::from_rows(
        "psx",
        &[RetroRow { key: "SLES-01234-D2".into(), name: "Harbor Disc".into(), ..RetroRow::default() }],
    );
    let v_psx = CatalogView::build(StorePlatform::PlayStation, &psx, Some(&ranks), &[]);
    assert!(v_psx.entry(0).unwrap().has_achievements());

    // Duplicate Collection IDs are shadowed cleanly without unreachable shelves.
    let c1 = Collection {
        id: "same".into(),
        platform: "sg1000".into(),
        category: "top".into(),
        title: "First".into(),
        creator: "Maker".into(),
        source_url: "https://example.org/1".into(),
        expected_count: 1,
        entries: vec![CollectionEntry { rank: SlotRank::Rank(1), key: "01932df9".into(), note: String::new() }],
    };
    let c2 = Collection { title: "Second".into(), ..c1.clone() };
    let v_dup = CatalogView::build(StorePlatform::Sg1000, &table, None, &[c1.clone(), c2.clone()]);
    assert_eq!(v_dup.available_shelves().iter().filter(|shelf| matches!(shelf.id, ShelfId::Collection(_))).count(), 1);
    assert_eq!(
        available_shelves(StorePlatform::Sg1000, None, &[c1, c2])
            .iter()
            .filter(|shelf| matches!(shelf.id, ShelfId::Collection(_)))
            .count(),
        1
    );

    // Modified-only view hides shelves unless hacks are enabled.
    let hack_only = RetroTable::from_rows(
        "gba",
        &[RetroRow { key: "h1".into(), name: "Mod One".into(), is_hack: true, ..RetroRow::default() }],
    );
    let r_hack = RanksTable::parse_tsv(concat!(
        "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\n",
        "h1\t1\t\t\t0\t0\t\t0\n",
    ))
    .unwrap();
    let v_hack = CatalogView::build(StorePlatform::Gba, &hack_only, Some(&r_hack), &[]);
    assert!(v_hack.available_shelves().is_empty());
    assert_eq!(
        v_hack.available_shelves_for(true).iter().map(|shelf| (&shelf.id, shelf.count)).collect::<Vec<_>>(),
        vec![(&ShelfId::All, 1), (&ShelfId::MostPopular, 1)]
    );
}

#[test]
fn popular_sort_falls_back_to_retro_achievements_and_merges_multi_ranks() {
    let table = RetroTable::from_rows(
        "gba",
        &[
            row("gba-a", "Amber Ridge", "USA", Some(2001), false),
            row("gba-b", "Boreal Echo", "USA", Some(2002), false),
            row("gba-c", "Cobalt Drift", "USA", Some(2003), false),
            row("gba-d", "Lantern Echo", "USA", Some(2004), false),
            row("gba-e", "Zorbel Run", "USA", Some(2005), false),
        ],
    );
    let retro_ranks = RanksTable::parse_tsv(concat!(
        "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n",
        "gba-b\t101\t\t20\t400\t\t\n",
        "gba-c\t102\t\t30\t400\t\t\n",
        "gba-d\t103\t500\t10\t100\t\t\n",
        "gba-e\t104\t\t45\t870\t\t\n",
    ))
    .unwrap();

    // RetroGamesInfo ranks order RA rows ahead of unranked Amber Ridge.
    let retro_view = CatalogView::build(StorePlatform::Gba, &table, Some(&retro_ranks), &[]);
    let keys: Vec<String> = retro_view
        .query_entries(&Query { sort: StoreSort::Popular, ..Query::default() })
        .into_iter()
        .map(|entry| entry.key)
        .collect();
    assert_eq!(keys, ["gba-d", "gba-e", "gba-c", "gba-b", "gba-a"]);
    assert_eq!(
        retro_view.available_shelves().iter().map(|shelf| (&shelf.id, shelf.count)).collect::<Vec<_>>(),
        vec![(&ShelfId::All, 5), (&ShelfId::Achievements, 4)]
    );

    // Extras wins pop_rank; retro fills missing RA stats.
    let extras_ranks = RanksTable::parse_tsv(concat!(
        "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\n",
        "gba-a\t1\t94\t\t0\t0\t\t2\n",
        "gba-b\t2\t88\t\t0\t0\t\t1\n",
    ))
    .unwrap();
    let merged = CatalogView::build_multi(StorePlatform::Gba, &table, &[extras_ranks, retro_ranks], &[]);
    let merged_keys: Vec<String> = merged
        .query_entries(&Query { sort: StoreSort::Popular, ..Query::default() })
        .into_iter()
        .map(|entry| entry.key)
        .collect();
    assert_eq!(merged_keys, ["gba-a", "gba-b", "gba-d", "gba-e", "gba-c"]);
    let boreal = merged.iter().find(|entry| entry.key() == "gba-b").unwrap();
    assert_eq!(
        (boreal.pop_rank(), boreal.rating_tenths(), boreal.ra_pts(), boreal.ra_achievements()),
        (Some(2), Some(88), 400, 20)
    );
}
