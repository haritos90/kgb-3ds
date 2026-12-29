//! Regression tests for degraded extras sync with cached store index.

use ed25519_compact::{KeyPair, Seed};

use super::super::StorePlatform;
use super::super::sync::loader::{PlatformLoad, load_platform_catalog};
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
