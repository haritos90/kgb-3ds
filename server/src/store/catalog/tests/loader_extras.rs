//! Regression tests for degraded extras sync with cached store index.

use ed25519_compact::{KeyPair, Seed};

use super::super::sync::loader::{PlatformLoad, load_platform_catalog};
use super::super::{Query, ShelfId, StorePlatform, StoreSort};
use super::loader::{EXTRAS_BASE, RETRO_BASE, SAMPLE_COMMIT, StubFetcher, make_sync, pack_gzip, sha_hex};
use super::mock::MockFs;
use crate::homebrew::fetch::FetchError;

struct RetroFixtures {
    store_idx: Vec<u8>,
    store_sig: Vec<u8>,
    cols_gz: Vec<u8>,
    retro_idx: Vec<u8>,
    retro_sig: Vec<u8>,
    snes_gz: Vec<u8>,
    nes_gz: Vec<u8>,
    fds_gz: Vec<u8>,
}

fn build_fixtures(extras_pair: &KeyPair, retro_pair: &KeyPair) -> RetroFixtures {
    let snes_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\nsnes-1\tAmber Valley\tUSA\t1994\tHarbor\t0\n";
    let nes_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\nnes-1\tPixel Trail\tUSA\t1988\tHarbor\t0\n";
    let fds_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\nfds-1\tDisk Voyage\tJPN\t1987\tHarbor\t0\n";
    let snes_gz = pack_gzip(snes_tsv.as_bytes());
    let nes_gz = pack_gzip(nes_tsv.as_bytes());
    let fds_gz = pack_gzip(fds_tsv.as_bytes());

    let retro_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\n\
         fds\t1\t{}\t{}\t{}\n\
         nes\t1\t{}\t{}\t{}\n\
         snes\t1\t{}\t{}\t{}\n",
        sha_hex(fds_tsv.as_bytes()),
        fds_tsv.len(),
        fds_gz.len(),
        sha_hex(nes_tsv.as_bytes()),
        nes_tsv.len(),
        nes_gz.len(),
        sha_hex(snes_tsv.as_bytes()),
        snes_tsv.len(),
        snes_gz.len(),
    );
    let retro_sig = retro_pair.sk.sign(retro_idx.as_bytes(), None);

    let rank_header =
        "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\n";
    let snes_ranks = format!("{rank_header}snes-1\t1\t93\t300\t30\t250\t140\t0\n");
    let nes_ranks = format!("{rank_header}nes-1\t2\t88\t100\t10\t100\t120\t0\n");
    let fds_ranks = format!("{rank_header}fds-1\t3\t90\t120\t12\t150\t130\t0\n");
    let snes_ranks_gz = pack_gzip(snes_ranks.as_bytes());
    let nes_ranks_gz = pack_gzip(nes_ranks.as_bytes());
    let fds_ranks_gz = pack_gzip(fds_ranks.as_bytes());

    let cols_tsv = "kgb-collections\t1\n\
                    C\tsnes-picks\tsnes\ttop\tSNES Picks\tCoast Guild\thttps://example.org/s\t1\n\
                    M\tsnes-picks\t1\tsnes-1\tStandout classic.\n";
    let cols_gz = pack_gzip(cols_tsv.as_bytes());

    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700005000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n\
         collections\tall\t{}\t{}\t{}\t1\tentries=1;packed_sha256={};path=collections.tsv.gz\n\
         ranks\tfds\t{}\t{}\t{}\t1\tpacked_sha256={};path=ranks/fds.ranks.tsv.gz\n\
         ranks\tnes\t{}\t{}\t{}\t1\tpacked_sha256={};path=ranks/nes.ranks.tsv.gz\n\
         ranks\tsnes\t{}\t{}\t{}\t1\tpacked_sha256={};path=ranks/snes.ranks.tsv.gz\n",
        sha_hex(retro_idx.as_bytes()),
        sha_hex(cols_tsv.as_bytes()),
        cols_tsv.len(),
        cols_gz.len(),
        sha_hex(&cols_gz),
        sha_hex(fds_ranks.as_bytes()),
        fds_ranks.len(),
        fds_ranks_gz.len(),
        sha_hex(&fds_ranks_gz),
        sha_hex(nes_ranks.as_bytes()),
        nes_ranks.len(),
        nes_ranks_gz.len(),
        sha_hex(&nes_ranks_gz),
        sha_hex(snes_ranks.as_bytes()),
        snes_ranks.len(),
        snes_ranks_gz.len(),
        sha_hex(&snes_ranks_gz),
    );
    let store_sig = extras_pair.sk.sign(store_idx.as_bytes(), None);

    RetroFixtures {
        store_idx: store_idx.into_bytes(),
        store_sig: store_sig.as_ref().to_vec(),
        cols_gz,
        retro_idx: retro_idx.into_bytes(),
        retro_sig: retro_sig.as_ref().to_vec(),
        snes_gz,
        nes_gz,
        fds_gz,
    }
}

fn degraded_fetcher(fx: &RetroFixtures, err: FetchError) -> StubFetcher {
    let mut fetcher = StubFetcher::new();
    fetcher.set_err(format!("{EXTRAS_BASE}/store.index.tsv"), err.clone());
    fetcher.set_err(format!("{EXTRAS_BASE}/collections.tsv.gz"), err.clone());
    fetcher.set_err(format!("{EXTRAS_BASE}/ranks/snes.ranks.tsv.gz"), err.clone());
    fetcher.set_err(format!("{EXTRAS_BASE}/ranks/nes.ranks.tsv.gz"), err.clone());
    fetcher.set_err(format!("{EXTRAS_BASE}/ranks/fds.ranks.tsv.gz"), err);
    fetcher.set(format!("{RETRO_BASE}/tables/index.tsv"), fx.retro_idx.clone());
    fetcher.set(format!("{RETRO_BASE}/tables/index.tsv.sig"), fx.retro_sig.clone());
    fetcher.set(format!("{RETRO_BASE}/tables/snes.tsv.gz"), fx.snes_gz.clone());
    fetcher.set(format!("{RETRO_BASE}/tables/nes.tsv.gz"), fx.nes_gz.clone());
    fetcher.set(format!("{RETRO_BASE}/tables/fds.tsv.gz"), fx.fds_gz.clone());
    fetcher
}

#[test]
fn failed_extras_skips_uncached_ranks_and_collections_and_keeps_cached_collections() {
    let extras_pair = KeyPair::from_seed(Seed::new([0x71; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x72; Seed::BYTES]));
    let sync = make_sync(Some(&extras_pair), &retro_pair);
    let fx = build_fixtures(&extras_pair, &retro_pair);
    let never = || false;

    for extras_err in [FetchError::TimedOut, FetchError::Status(500, None)] {
        // Pre-cache store.index.signed only; leave ranks and collections uncached.
        let fs = MockFs::new();
        let mut seed_net = StubFetcher::new();
        seed_net.set(format!("{EXTRAS_BASE}/store.index.tsv"), fx.store_idx.clone());
        seed_net.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), fx.store_sig.clone());
        sync.refresh_index(&fs, &seed_net, &never).unwrap();

        let fetcher = degraded_fetcher(&fx, extras_err.clone());
        let PlatformLoad::Ready(snes) =
            load_platform_catalog(&sync, &fs, Some(&fetcher), StorePlatform::Snes, false, &never)
        else {
            panic!("expected Ready SNES bundle on {extras_err:?}");
        };
        assert_eq!(snes.view.len(), 1);
        assert!(snes.collections.is_empty());

        let PlatformLoad::Ready(nes) =
            load_platform_catalog(&sync, &fs, Some(&fetcher), StorePlatform::Nes, false, &never)
        else {
            panic!("expected Ready NES bundle on {extras_err:?}");
        };
        assert_eq!(nes.view.len(), 2);

        let calls = fetcher.calls();
        assert!(
            !calls.iter().any(|url| url.contains("/ranks/") || url.ends_with("/collections.tsv.gz")),
            "failed extras must not fetch uncached ranks or collections: {calls:?}"
        );
        assert!(calls.iter().any(|url| url.ends_with("/tables/snes.tsv.gz")));
        assert!(calls.iter().any(|url| url.ends_with("/tables/nes.tsv.gz")));
        assert!(calls.iter().any(|url| url.ends_with("/tables/fds.tsv.gz")));
    }

    // Cached collections still load offline when extras refresh fails.
    let fs = MockFs::new();
    let mut seed_net = StubFetcher::new();
    seed_net.set(format!("{EXTRAS_BASE}/store.index.tsv"), fx.store_idx.clone());
    seed_net.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), fx.store_sig.clone());
    seed_net.set(format!("{EXTRAS_BASE}/collections.tsv.gz"), fx.cols_gz.clone());
    let idx = sync.refresh_index(&fs, &seed_net, &never).unwrap();
    sync.ensure_collections(&fs, &seed_net, &idx, &never).unwrap();

    let fetcher = degraded_fetcher(&fx, FetchError::TimedOut);
    let PlatformLoad::Ready(snes) =
        load_platform_catalog(&sync, &fs, Some(&fetcher), StorePlatform::Snes, false, &never)
    else {
        panic!("expected Ready SNES bundle with cached collections");
    };
    assert_eq!(snes.view.collection_title("snes-picks"), Some("SNES Picks"));
    let calls = fetcher.calls();
    assert!(
        !calls.iter().any(|url| url.contains("/ranks/") || url.ends_with("/collections.tsv.gz")),
        "failed extras must read collections from SD only: {calls:?}"
    );
}

fn retro_ranks_online(extras_pair: &KeyPair, retro_pair: &KeyPair) -> (StubFetcher, String, Vec<u8>) {
    let gba_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\n\
                   gba-1\tAmber Ridge\tUSA\t2001\tHarbor\t0\n\
                   gba-2\tCobalt Drift\tUSA\t2004\tHarbor\t0\n\
                   gba-3\tZorbel Run\tUSA\t2003\tHarbor\t0\n";
    let gba_gz = pack_gzip(gba_tsv.as_bytes());
    let retro_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\ngba\t3\t{}\t{}\t{}\n",
        sha_hex(gba_tsv.as_bytes()),
        gba_tsv.len(),
        gba_gz.len()
    );
    let retro_sig = retro_pair.sk.sign(retro_idx.as_bytes(), None).as_ref().to_vec();
    let retro_ranks_tsv = "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n\
                           gba-2\t501\t\t30\t400\t\t\n\
                           gba-3\t502\t\t50\t900\t\t\n";
    let retro_ranks_gz = pack_gzip(retro_ranks_tsv.as_bytes());
    let ranks_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\ngba.ranks\t2\t{}\t{}\t{}\n",
        sha_hex(retro_ranks_tsv.as_bytes()),
        retro_ranks_tsv.len(),
        retro_ranks_gz.len()
    );
    let ranks_sig = retro_pair.sk.sign(ranks_idx.as_bytes(), None).as_ref().to_vec();
    let store_no_ranks = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700006000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n",
        sha_hex(retro_idx.as_bytes()),
    );
    let store_sig = extras_pair.sk.sign(store_no_ranks.as_bytes(), None).as_ref().to_vec();

    let mut net = StubFetcher::new();
    net.set(format!("{EXTRAS_BASE}/store.index.tsv"), store_no_ranks.into_bytes());
    net.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), store_sig);
    net.set(format!("{RETRO_BASE}/tables/index.tsv"), retro_idx.as_bytes().to_vec());
    net.set(format!("{RETRO_BASE}/tables/index.tsv.sig"), retro_sig.clone());
    net.set(format!("{RETRO_BASE}/tables/gba.tsv.gz"), gba_gz);
    net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv"), ranks_idx.into_bytes());
    net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv.sig"), ranks_sig);
    net.set(format!("{RETRO_BASE}/tables/gba.ranks.tsv.gz"), retro_ranks_gz);
    (net, retro_idx, retro_sig)
}

#[test]
fn platform_loader_joins_retro_ranks_alone_and_with_extras_priority() {
    let extras_pair = KeyPair::from_seed(Seed::new([0x73; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x74; Seed::BYTES]));
    let sync = make_sync(Some(&extras_pair), &retro_pair);
    let never = || false;
    let (mut net, retro_idx, retro_sig) = retro_ranks_online(&extras_pair, &retro_pair);
    let pop_keys = |bundle: &super::super::sync::loader::PlatformBundle| -> Vec<String> {
        bundle
            .view
            .query_entries(&Query { sort: StoreSort::Popular, ..Query::default() })
            .into_iter()
            .map(|entry| entry.key)
            .collect()
    };

    // Store index without ranks still loads retro RA ranks.
    let fs = MockFs::new();
    let PlatformLoad::Ready(online) = load_platform_catalog(&sync, &fs, Some(&net), StorePlatform::Gba, false, &never)
    else {
        panic!("expected Ready GBA with retro ranks");
    };
    assert_eq!(pop_keys(&online), ["gba-3", "gba-2", "gba-1"]);
    assert!(online.view.available_shelves().iter().any(|shelf| shelf.id == ShelfId::Achievements && shelf.count == 2));

    // Offline reload preserves retro ranks with zero network requests.
    let zero_net = StubFetcher::new();
    let PlatformLoad::Ready(cached) =
        load_platform_catalog(&sync, &fs, Some(&zero_net), StorePlatform::Gba, false, &never)
    else {
        panic!("expected cached Ready GBA with retro ranks");
    };
    assert_eq!(zero_net.call_count(), 0);
    assert_eq!(pop_keys(&cached), ["gba-3", "gba-2", "gba-1"]);

    // Forced sync falls back to cached retro ranks.
    let mut ranks_500 = StubFetcher::new();
    ranks_500.set(format!("{RETRO_BASE}/tables/index.tsv"), retro_idx.as_bytes().to_vec());
    ranks_500.set(format!("{RETRO_BASE}/tables/index.tsv.sig"), retro_sig);
    ranks_500.set_err(format!("{RETRO_BASE}/tables/ranks.index.tsv"), FetchError::Status(500, None));
    let PlatformLoad::Ready(fallback) =
        load_platform_catalog(&sync, &fs, Some(&ranks_500), StorePlatform::Gba, true, &never)
    else {
        panic!("expected Ready GBA with fallback cached retro ranks");
    };
    assert_eq!(pop_keys(&fallback), ["gba-3", "gba-2", "gba-1"]);

    // Extras ranks take priority while retro ranks supplement.
    let extras_ranks_tsv = "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\n\
         gba-1\t1\t95\t\t0\t0\t\t0\n\
         gba-2\t2\t90\t500\t40\t600\t160\t1\n";
    let extras_ranks_gz = pack_gzip(extras_ranks_tsv.as_bytes());
    let store_with_ranks = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700007000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n\
         ranks\tgba\t{}\t{}\t{}\t2\tpacked_sha256={};path=ranks/gba.ranks.tsv.gz\n",
        sha_hex(retro_idx.as_bytes()),
        sha_hex(extras_ranks_tsv.as_bytes()),
        extras_ranks_tsv.len(),
        extras_ranks_gz.len(),
        sha_hex(&extras_ranks_gz),
    );
    let store_sig = extras_pair.sk.sign(store_with_ranks.as_bytes(), None).as_ref().to_vec();
    net.set(format!("{EXTRAS_BASE}/store.index.tsv"), store_with_ranks.into_bytes());
    net.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), store_sig);
    net.set(format!("{EXTRAS_BASE}/ranks/gba.ranks.tsv.gz"), extras_ranks_gz);

    let PlatformLoad::Ready(both) = load_platform_catalog(&sync, &fs, Some(&net), StorePlatform::Gba, true, &never)
    else {
        panic!("expected Ready GBA with both rank sources");
    };
    assert_eq!(pop_keys(&both), ["gba-1", "gba-2", "gba-3"]);
    let row2 = both.view.iter().find(|entry| entry.key() == "gba-2").unwrap();
    let row3 = both.view.iter().find(|entry| entry.key() == "gba-3").unwrap();
    assert_eq!((row2.pop_rank(), row2.ra_pts(), row2.ra_users()), (Some(2), 600, Some(500)));
    assert_eq!((row3.pop_rank(), row3.ra_pts(), row3.ra_achievements()), (None, 900, 50));
    assert!(both.view.available_shelves().iter().any(|shelf| shelf.id == ShelfId::Achievements && shelf.count == 2));
}

#[test]
fn upgraded_cached_retro_table_fetches_missing_ra_ranks_and_degrades_offline() {
    let extras_pair = KeyPair::from_seed(Seed::new([0x75; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x76; Seed::BYTES]));
    let sync = make_sync(Some(&extras_pair), &retro_pair);
    let never = || false;
    let fs = MockFs::new();

    // Seed v0.41-style cache: retro index and GBA table only.
    let gba_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\n\
                   gba-1\tAmber Ridge\tUSA\t2001\tHarbor\t0\n\
                   gba-2\tCobalt Drift\tUSA\t2004\tHarbor\t0\n\
                   gba-3\tZorbel Run\tUSA\t2003\tHarbor\t0\n";
    let gba_gz = pack_gzip(gba_tsv.as_bytes());
    let retro_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\ngba\t3\t{}\t{}\t{}\n",
        sha_hex(gba_tsv.as_bytes()),
        gba_tsv.len(),
        gba_gz.len(),
    );
    let retro_sig = retro_pair.sk.sign(retro_idx.as_bytes(), None).as_ref().to_vec();
    let mut seed = StubFetcher::new();
    seed.set(format!("{RETRO_BASE}/tables/index.tsv"), retro_idx.into_bytes());
    seed.set(format!("{RETRO_BASE}/tables/index.tsv.sig"), retro_sig);
    seed.set(format!("{RETRO_BASE}/tables/gba.tsv.gz"), gba_gz);
    let idx = sync.refresh_retro_index(&fs, &seed, None, &never).unwrap();
    sync.ensure_retro_table(&fs, &seed, &idx, "gba", &never).unwrap();
    assert!(sync.load_cached_retro_ranks_index(&fs).unwrap().is_none());

    // Offline visit degrades gracefully and opens cached GBA.
    let mut offline = StubFetcher::new();
    offline.set_err(format!("{RETRO_BASE}/tables/ranks.index.tsv"), FetchError::NoNetwork);
    let PlatformLoad::Ready(off) = load_platform_catalog(&sync, &fs, Some(&offline), StorePlatform::Gba, false, &never)
    else {
        panic!("expected Ready cached GBA offline");
    };
    assert_eq!(off.view.len(), 3);

    // Online visit fetches only ranks index and GBA ranks.
    let ranks_tsv = "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n\
                     gba-2\t501\t\t30\t400\t\t\n\
                     gba-3\t502\t\t50\t900\t\t\n";
    let ranks_gz = pack_gzip(ranks_tsv.as_bytes());
    let ranks_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\ngba.ranks\t2\t{}\t{}\t{}\n",
        sha_hex(ranks_tsv.as_bytes()),
        ranks_tsv.len(),
        ranks_gz.len(),
    );
    let ranks_sig = retro_pair.sk.sign(ranks_idx.as_bytes(), None).as_ref().to_vec();
    let mut ranks_only = StubFetcher::new();
    ranks_only.set(format!("{RETRO_BASE}/tables/ranks.index.tsv"), ranks_idx.into_bytes());
    ranks_only.set(format!("{RETRO_BASE}/tables/ranks.index.tsv.sig"), ranks_sig);
    ranks_only.set(format!("{RETRO_BASE}/tables/gba.ranks.tsv.gz"), ranks_gz);

    let PlatformLoad::Ready(upgraded) =
        load_platform_catalog(&sync, &fs, Some(&ranks_only), StorePlatform::Gba, false, &never)
    else {
        panic!("expected Ready GBA with fetched RA ranks");
    };
    let pop: Vec<String> = upgraded
        .view
        .query_entries(&Query { sort: StoreSort::Popular, ..Query::default() })
        .into_iter()
        .map(|entry| entry.key)
        .collect();
    assert_eq!(pop, ["gba-3", "gba-2", "gba-1"]);
    assert!(
        upgraded.view.available_shelves().iter().any(|shelf| shelf.id == ShelfId::Achievements && shelf.count == 2)
    );
    assert!(
        !ranks_only.calls().iter().any(|url| url.ends_with("/tables/index.tsv") || url.ends_with("/tables/gba.tsv.gz"))
    );

    // Next visit hits SD cache with zero requests.
    let zero = StubFetcher::new();
    let PlatformLoad::Ready(cached) = load_platform_catalog(&sync, &fs, Some(&zero), StorePlatform::Gba, false, &never)
    else {
        panic!("expected Ready cached GBA");
    };
    assert_eq!(zero.call_count(), 0);
    assert!(cached.view.available_shelves().iter().any(|shelf| shelf.id == ShelfId::Achievements && shelf.count == 2));
}

#[test]
fn updated_indexes_after_games_check_fetch_new_sidecars_and_keep_offline() {
    let extras_pair = KeyPair::from_seed(Seed::new([0x77; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x78; Seed::BYTES]));
    let sync = make_sync(Some(&extras_pair), &retro_pair);
    let never = || false;
    let fs = MockFs::new();
    let (v1_net, retro_idx, retro_sig) = retro_ranks_online(&extras_pair, &retro_pair);

    // Initial load caches v1 GBA table and ranks.
    let PlatformLoad::Ready(v1) = load_platform_catalog(&sync, &fs, Some(&v1_net), StorePlatform::Gba, false, &never)
    else {
        panic!("expected Ready v1 GBA");
    };
    assert!(v1.collections.is_empty());

    // Publish updated ranks and curated collection via index refresh.
    let ranks_v2 = "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n\
                    gba-1\t503\t\t60\t1200\t\t\n";
    let ranks_v2_gz = pack_gzip(ranks_v2.as_bytes());
    let ranks_idx_v2 = format!(
        "table\trows\tsha256\tbytes\tpacked\ngba.ranks\t1\t{}\t{}\t{}\n",
        sha_hex(ranks_v2.as_bytes()),
        ranks_v2.len(),
        ranks_v2_gz.len(),
    );
    let ranks_sig_v2 = retro_pair.sk.sign(ranks_idx_v2.as_bytes(), None).as_ref().to_vec();
    let cols_v2 = "kgb-collections\t1\n\
                   C\tgba-v2\tgba\ttop\tHarbor Picks\tCoast Club\thttps://example.org/h\t1\n\
                   M\tgba-v2\t1\tgba-1\tUpdated pick.\n";
    let cols_v2_gz = pack_gzip(cols_v2.as_bytes());
    let store_v2 = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700009000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n\
         collections\tall\t{}\t{}\t{}\t1\tentries=1;packed_sha256={};path=collections.tsv.gz\n",
        sha_hex(retro_idx.as_bytes()),
        sha_hex(cols_v2.as_bytes()),
        cols_v2.len(),
        cols_v2_gz.len(),
        sha_hex(&cols_v2_gz),
    );
    let store_sig_v2 = extras_pair.sk.sign(store_v2.as_bytes(), None).as_ref().to_vec();

    let mut idx_net = StubFetcher::new();
    idx_net.set(format!("{EXTRAS_BASE}/store.index.tsv"), store_v2.into_bytes());
    idx_net.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), store_sig_v2);
    idx_net.set(format!("{RETRO_BASE}/tables/index.tsv"), retro_idx.into_bytes());
    idx_net.set(format!("{RETRO_BASE}/tables/index.tsv.sig"), retro_sig);
    idx_net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv"), ranks_idx_v2.into_bytes());
    idx_net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv.sig"), ranks_sig_v2);
    assert!(sync.refresh_signed_indexes(&fs, &idx_net, &never));

    // Cached base GBA fetches only updated ranks and collections.
    let mut sidecars = StubFetcher::new();
    sidecars.set(format!("{RETRO_BASE}/tables/gba.ranks.tsv.gz"), ranks_v2_gz);
    sidecars.set(format!("{EXTRAS_BASE}/collections.tsv.gz"), cols_v2_gz);
    let PlatformLoad::Ready(v2) = load_platform_catalog(&sync, &fs, Some(&sidecars), StorePlatform::Gba, false, &never)
    else {
        panic!("expected Ready v2 GBA");
    };
    let top = v2.view.query_entries(&Query { sort: StoreSort::Popular, ..Query::default() });
    assert_eq!(top[0].key, "gba-1");
    assert_eq!(v2.view.collection_title("gba-v2"), Some("Harbor Picks"));
    assert_eq!(sidecars.call_count(), 2);

    // Offline reload preserves updated sidecars with zero requests.
    let mut offline = StubFetcher::new();
    offline.set_err(format!("{RETRO_BASE}/tables/gba.ranks.tsv.gz"), FetchError::NoNetwork);
    offline.set_err(format!("{EXTRAS_BASE}/collections.tsv.gz"), FetchError::NoNetwork);
    let PlatformLoad::Ready(kept) =
        load_platform_catalog(&sync, &fs, Some(&offline), StorePlatform::Gba, false, &never)
    else {
        panic!("expected Ready offline GBA");
    };
    assert_eq!(offline.call_count(), 0);
    assert_eq!(kept.view.collection_title("gba-v2"), Some("Harbor Picks"));
    let kept_top = kept.view.query_entries(&Query { sort: StoreSort::Popular, ..Query::default() });
    assert_eq!(kept_top[0].key, "gba-1");

    // Unchanged collections stay intact when newer ranks fail offline.
    let ranks_v3_idx = format!("table\trows\tsha256\tbytes\tpacked\ngba.ranks\t1\t{}\t99\t99\n", sha_hex(b"v3"));
    let ranks_v3_sig = retro_pair.sk.sign(ranks_v3_idx.as_bytes(), None).as_ref().to_vec();
    let mut v3_idx_net = StubFetcher::new();
    v3_idx_net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv"), ranks_v3_idx.into_bytes());
    v3_idx_net.set(format!("{RETRO_BASE}/tables/ranks.index.tsv.sig"), ranks_v3_sig);
    sync.refresh_retro_ranks_index(&fs, &v3_idx_net, &never).unwrap();
    let PlatformLoad::Ready(partial_off) =
        load_platform_catalog(&sync, &fs, Some(&offline), StorePlatform::Gba, false, &never)
    else {
        panic!("expected Ready GBA with cached collection offline");
    };
    assert_eq!(partial_off.view.len(), 3);
    assert_eq!(partial_off.view.collection_title("gba-v2"), Some("Harbor Picks"));
}
