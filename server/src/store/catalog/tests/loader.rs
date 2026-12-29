//! Tests for catalog cache-first loaders, table merge, and bookmark toggles.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Mutex;

use ed25519_compact::{KeyPair, Seed};
use miniz_oxide::deflate::{compress_to_vec, compress_to_vec_zlib};
use sha2::{Digest, Sha256};

use super::super::super::details::ShotLayout;
use super::super::super::extras::shard::{SHARD_COUNT, ShardCache};
use super::super::bookmarks::{self, BookmarkKey};
use super::super::cache_fs::{LEGACY_PLAY_LATER_TXT, StoreCacheFs};
use super::super::sync::loader::{
    DescOutcome, PlatformLoad, ShotsOutcome, load_description, load_game_shots, load_platform_catalog,
};
use super::super::sync::{StoreFetcher, StoreSources, StoreSync, SyncError};
use super::super::{RetroMedia, RetroRow, RetroTable, StorePlatform, resolve_desc_shard};
use super::mock::MockFs;
use crate::bytes::hex;
use crate::failure::Failure;
use crate::homebrew::fetch::FetchError;
use crate::storage::PLAY_LATER_FILE;

pub(super) const SAMPLE_COMMIT: &str = "657f94d9c57ffab3fd653d11ac0364120f9ddb35";
pub(super) const EXTRAS_BASE: &str = "https://example.org/extras";
pub(super) const RETRO_BASE: &str = "https://example.org/retro";

pub(super) struct StubFetcher {
    replies: HashMap<String, Result<Vec<u8>, FetchError>>,
    calls: Mutex<Vec<String>>,
}

impl StubFetcher {
    pub(super) fn new() -> StubFetcher {
        StubFetcher { replies: HashMap::new(), calls: Mutex::new(Vec::new()) }
    }

    pub(super) fn set(&mut self, url: impl Into<String>, bytes: Vec<u8>) {
        self.replies.insert(url.into(), Ok(bytes));
    }

    pub(super) fn set_signed(&mut self, url: &str, body: Vec<u8>, pair: &KeyPair) {
        self.set(format!("{url}.sig"), pair.sk.sign(&body, None).as_ref().to_vec());
        self.set(url, body);
    }

    pub(super) fn set_err(&mut self, url: impl Into<String>, err: FetchError) {
        self.replies.insert(url.into(), Err(err));
    }

    pub(super) fn call_count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }

    pub(super) fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl StoreFetcher for StubFetcher {
    fn fetch_capped(&self, url: &str, max_bytes: usize, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, SyncError> {
        if stop() {
            return Err(SyncError::Cancelled);
        }
        self.calls.lock().unwrap().push(url.into());
        match self.replies.get(url) {
            Some(Ok(bytes)) if bytes.len() <= max_bytes => Ok(bytes.clone()),
            Some(Ok(_)) => Err(SyncError::TooLarge),
            Some(Err(err)) => Err(err.clone().into()),
            None => Err(SyncError::HttpStatus(404)),
        }
    }
}

pub(super) fn pack_gzip(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 2, 0xFF];
    out.extend(compress_to_vec(raw, 6));
    out.extend(crc32fast::hash(raw).to_le_bytes());
    out.extend((raw.len() as u32).to_le_bytes());
    out
}

pub(super) fn sha_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes)).to_ascii_lowercase()
}

fn row(key: &str, name: &str) -> RetroRow {
    RetroRow { key: key.into(), name: name.into(), region: "USA".into(), ..RetroRow::default() }
}

#[test]
fn retro_table_merged_deduplicates_keys_and_reuses_single_table() {
    let empty = RetroTable::merged("arcade", &[]);
    assert!(empty.is_empty() && empty.platform() == "arcade");

    let one = RetroTable::from_rows("gba", &[row("gba-1", "Amber Ridge")]);
    assert_eq!(RetroTable::merged("gba", std::slice::from_ref(&one)), one);

    let first = RetroTable::from_rows("fbneo", &[row("f1", "Harbor Run"), row("shared", "Shared One")]);
    let second = RetroTable::from_rows("mame2003", &[row("SHARED", "Dup Case"), row("m1", "Lantern Drift")]);
    let merged = RetroTable::merged("arcade", &[first, second]);
    assert_eq!(merged.platform(), "arcade");
    let keys: Vec<&str> = merged.iter().map(crate::store::catalog::RetroRowRef::key).collect();
    assert_eq!(keys, ["f1", "shared", "m1"]);
}

#[test]
fn cache_fs_migrates_legacy_play_later_txt_and_bumps_bookmark_turn() {
    let fs = MockFs::new();
    let cache = StoreCacheFs::default();
    fs.seed_file(LEGACY_PLAY_LATER_TXT, b"0004000000055D00\n");

    let loaded = cache.load_bookmarks_migrating(&fs).unwrap();
    let ctr = BookmarkKey::for_platform(StorePlatform::ThreeDs, "0004000000055d00").unwrap();
    assert!(loaded.contains(&ctr));

    // TSV play-later beats legacy txt when bookmarks are absent.
    fs.seed_file(PLAY_LATER_FILE, b"0004000000010200\t1700000000\tAmber Hollow\n");
    let tsv_loaded = cache.load_bookmarks_migrating(&fs).unwrap();
    let tsv_ctr = BookmarkKey::for_platform(StorePlatform::ThreeDs, "0004000000010200").unwrap();
    assert!(tsv_loaded.contains(&tsv_ctr));

    let before = bookmarks::turn();
    let gba = BookmarkKey::for_platform(StorePlatform::Gba, "bpee").unwrap();
    let (updated, turn_added) = cache.toggle_bookmark_with_turn(&fs, gba.clone(), true).unwrap().unwrap();
    assert!(updated.contains(&tsv_ctr) && updated.contains(&gba));
    assert_ne!(turn_added, before);

    // No-op toggle preserves the locked turn without bumping.
    let (same, turn_noop) = cache.toggle_bookmark_with_turn(&fs, gba.clone(), true).unwrap().unwrap();
    assert_eq!(same, updated);
    assert_eq!(turn_noop, turn_added);

    let (reloaded, turn_loaded) = cache.load_bookmarks_with_turn(&fs).unwrap();
    assert_eq!(reloaded, updated);
    assert_eq!(turn_loaded, turn_added);

    let removed = cache.toggle_bookmark(&fs, gba.clone(), false).unwrap().unwrap();
    assert!(!removed.contains(&gba) && removed.contains(&tsv_ctr));
}

pub(super) fn make_sync(extras: Option<&KeyPair>, retro: &KeyPair) -> StoreSync {
    StoreSync::new(
        StoreSources {
            extras_base_url: EXTRAS_BASE.into(),
            retro_base_url: RETRO_BASE.into(),
            extras_pubkey: extras.map(|pair| *pair.pk),
            retro_pubkey: *retro.pk,
        },
        StoreCacheFs::new("/3ds/kgb/store").unwrap(),
    )
}

fn seed_gba_fetcher(extras_pair: &KeyPair, retro_pair: &KeyPair) -> StubFetcher {
    let gba_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\n\
                   gba-1\tCobalt Drift\tUSA\t2004\tHarbor Labs\t0\n\
                   gba-2\tAmber Ridge\tEUR\t2001\tQuarrix\t0\n";
    let gba_gz = pack_gzip(gba_tsv.as_bytes());
    let retro_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\ngba\t2\t{}\t{}\t{}\n",
        sha_hex(gba_tsv.as_bytes()),
        gba_tsv.len(),
        gba_gz.len()
    );
    let ranks_idx = format!("table\trows\tsha256\tbytes\tpacked\nsnes.ranks\t1\t{}\t1\t1\n", sha_hex(b"r"));

    let ranks_tsv = "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\n\
                     gba-1\t1\t91\t400\t24\t300\t150\t0\n";
    let ranks_gz = pack_gzip(ranks_tsv.as_bytes());
    let cols_tsv = "kgb-collections\t1\n\
                    C\tgba-gems\tgba\ttop\tCobalt Gems\tCurator A\thttps://example.org/g\t1\n\
                    M\tgba-gems\t1\tgba-1\tEssential pick.\n";
    let cols_gz = pack_gzip(cols_tsv.as_bytes());
    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700001000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n\
         collections\tall\t{}\t{}\t{}\t1\tentries=1;packed_sha256={};path=collections.tsv.gz\n\
         ranks\tgba\t{}\t{}\t{}\t1\tpacked_sha256={};path=ranks/gba.ranks.tsv.gz\n",
        sha_hex(retro_idx.as_bytes()),
        sha_hex(cols_tsv.as_bytes()),
        cols_tsv.len(),
        cols_gz.len(),
        sha_hex(&cols_gz),
        sha_hex(ranks_tsv.as_bytes()),
        ranks_tsv.len(),
        ranks_gz.len(),
        sha_hex(&ranks_gz),
    );
    let mut online = StubFetcher::new();
    online.set_signed(&format!("{EXTRAS_BASE}/store.index.tsv"), store_idx.into_bytes(), extras_pair);
    online.set(format!("{EXTRAS_BASE}/ranks/gba.ranks.tsv.gz"), ranks_gz);
    online.set(format!("{EXTRAS_BASE}/collections.tsv.gz"), cols_gz);
    online.set_signed(&format!("{RETRO_BASE}/tables/index.tsv"), retro_idx.into_bytes(), retro_pair);
    online.set_signed(&format!("{RETRO_BASE}/tables/ranks.index.tsv"), ranks_idx.into_bytes(), retro_pair);
    online.set(format!("{RETRO_BASE}/tables/gba.tsv.gz"), gba_gz);
    online
}

#[test]
fn platform_loader_reads_cache_first_syncs_with_custom_collections_and_reports_offline() {
    let fs = MockFs::new();
    let extras_pair = KeyPair::from_seed(Seed::new([0x31; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x32; Seed::BYTES]));
    let sync = make_sync(Some(&extras_pair), &retro_pair);
    let never = || false;

    // Uncached platform without fetcher reports NotDownloaded.
    let initial = load_platform_catalog(&sync, &fs, None, StorePlatform::Gba, false, &never);
    assert!(matches!(initial, PlatformLoad::NotDownloaded));

    // Uncached platform auto-fetch while offline returns Offline cleanly.
    let mut offline = StubFetcher::new();
    offline.set_err(format!("{EXTRAS_BASE}/store.index.tsv"), FetchError::NoNetwork);
    offline.set_err(format!("{RETRO_BASE}/tables/index.tsv"), FetchError::NoNetwork);
    let off = load_platform_catalog(&sync, &fs, Some(&offline), StorePlatform::Gba, false, &never);
    assert!(matches!(off, PlatformLoad::Offline));

    // Seed verified online payload + custom collection on SD.
    let custom_tsv = "kgb-collections\t1\n\
                      C\tuser-gba\tgba\tcustom\tLate Night GBA\tHarbor Club\thttps://example.org/u\t1\n\
                      M\tuser-gba\t1\tgba-2\tQuiet classic.\n";
    fs.seed_file(&sync.cache().custom_collection_path("late-night").unwrap(), custom_tsv.as_bytes());
    let online = seed_gba_fetcher(&extras_pair, &retro_pair);

    // Auto-fetch on cache miss downloads GBA, ranks, and collections.
    let PlatformLoad::Ready(bundle) =
        load_platform_catalog(&sync, &fs, Some(&online), StorePlatform::Gba, false, &never)
    else {
        panic!("expected Ready bundle");
    };
    assert_eq!(bundle.view.len(), 2);
    assert_eq!(bundle.view.collection_title("gba-gems"), Some("Cobalt Gems"));
    assert_eq!(bundle.view.collection_title("user-gba"), Some("Late Night GBA"));
    assert_eq!(bundle.collections.len(), 2);

    // Second open reads SD cache with zero network requests.
    let zero_net = StubFetcher::new();
    let PlatformLoad::Ready(cached) =
        load_platform_catalog(&sync, &fs, Some(&zero_net), StorePlatform::Gba, false, &never)
    else {
        panic!("expected cached Ready bundle");
    };
    assert_eq!(zero_net.call_count(), 0);
    assert_eq!(cached.view.len(), 2);
    assert_eq!(cached.collections.len(), 2);

    // Unpublished platform returns NotDownloaded without error.
    let missing = load_platform_catalog(&sync, &fs, Some(&online), StorePlatform::PlayStation, false, &never);
    assert!(matches!(missing, PlatformLoad::NotDownloaded));

    // Offline console visiting uncached SNES reports Offline despite cached index.
    let off_snes = load_platform_catalog(&sync, &fs, Some(&offline), StorePlatform::Snes, false, &never);
    assert!(matches!(off_snes, PlatformLoad::Offline));
}

#[test]
fn platform_loader_preserves_http_and_signature_failure_causes() {
    let fs = MockFs::new();
    let retro_pair = KeyPair::from_seed(Seed::new([0x33; Seed::BYTES]));
    let sync = make_sync(None, &retro_pair);
    let never = || false;

    let mut broken = StubFetcher::new();
    broken.set_err(format!("{RETRO_BASE}/tables/index.tsv"), FetchError::Status(500, None));
    let PlatformLoad::Failed(fault) =
        load_platform_catalog(&sync, &fs, Some(&broken), StorePlatform::Gba, false, &never)
    else {
        panic!("expected Failed outcome");
    };
    assert_eq!(fault.failure, Failure::SiteAnswered);

    let mut bad_sig = StubFetcher::new();
    bad_sig.set(format!("{RETRO_BASE}/tables/index.tsv"), b"table\trows\tsha256\tbytes\tpacked\n".to_vec());
    bad_sig.set(format!("{RETRO_BASE}/tables/index.tsv.sig"), vec![0u8; 64]);
    let PlatformLoad::Failed(sig_fault) =
        load_platform_catalog(&sync, &fs, Some(&bad_sig), StorePlatform::Gba, false, &never)
    else {
        panic!("expected signature Failed outcome");
    };
    assert_eq!(sig_fault.failure, Failure::PublishedSignatureWrong);
}

#[test]
fn outage_bypasses_stale_pin_and_optional_extras_errors_degrade_cleanly() {
    let fs = MockFs::new();
    let extras_pair = KeyPair::from_seed(Seed::new([0x35; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x36; Seed::BYTES]));
    let sync = make_sync(Some(&extras_pair), &retro_pair);
    let never = || false;

    // Cache GBA along with a pinned store.index.signed.
    let online = seed_gba_fetcher(&extras_pair, &retro_pair);
    assert!(matches!(
        load_platform_catalog(&sync, &fs, Some(&online), StorePlatform::Gba, false, &never),
        PlatformLoad::Ready(_)
    ));

    // HTTP 503 fails forced GBA and uncached SNES.
    let mut outage = StubFetcher::new();
    outage.set_err(format!("{EXTRAS_BASE}/store.index.tsv"), FetchError::Status(503, None));
    outage.set_err(format!("{RETRO_BASE}/tables/index.tsv"), FetchError::Status(503, None));
    for (plat, force) in [(StorePlatform::Gba, true), (StorePlatform::Snes, false)] {
        let PlatformLoad::Failed(fault) = load_platform_catalog(&sync, &fs, Some(&outage), plat, force, &never) else {
            panic!("expected Failed for {plat:?} during 503 outage");
        };
        assert_eq!(fault.failure, Failure::SiteAnswered);
    }

    // Optional extras 500, TimedOut, or DNS still yields Ready.
    let degraded_errs = [
        FetchError::Status(500, None),
        FetchError::TimedOut,
        FetchError::Unresolved(crate::net::dns::Failure::NotFound),
    ];
    for extras_err in degraded_errs {
        let fresh_fs = MockFs::new();
        let mut degraded = seed_gba_fetcher(&extras_pair, &retro_pair);
        degraded.set_err(format!("{EXTRAS_BASE}/store.index.tsv"), extras_err);
        let PlatformLoad::Ready(bundle) =
            load_platform_catalog(&sync, &fresh_fs, Some(&degraded), StorePlatform::Gba, false, &never)
        else {
            panic!("expected Ready despite optional extras failure");
        };
        assert_eq!(bundle.view.len(), 2);
    }
}

#[test]
fn partial_arcade_publication_revisit_reads_cache_with_zero_requests() {
    let fs = MockFs::new();
    let retro_pair = KeyPair::from_seed(Seed::new([0x37; Seed::BYTES]));
    let sync = make_sync(None, &retro_pair);
    let never = || false;

    let fbneo_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\nfb-1\tHarbor Run\tUSA\t1994\tQuarrix\t0\n";
    let fbneo_gz = pack_gzip(fbneo_tsv.as_bytes());
    let retro_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\nfbneo\t1\t{}\t{}\t{}\n",
        sha_hex(fbneo_tsv.as_bytes()),
        fbneo_tsv.len(),
        fbneo_gz.len()
    );
    let ranks_idx = format!("table\trows\tsha256\tbytes\tpacked\ngba.ranks\t1\t{}\t1\t1\n", sha_hex(b"r"));
    let mut online = StubFetcher::new();
    online.set_signed(&format!("{RETRO_BASE}/tables/index.tsv"), retro_idx.into_bytes(), &retro_pair);
    online.set_signed(&format!("{RETRO_BASE}/tables/ranks.index.tsv"), ranks_idx.into_bytes(), &retro_pair);
    online.set(format!("{RETRO_BASE}/tables/fbneo.tsv.gz"), fbneo_gz);

    let zero_net = StubFetcher::new();
    for web in [&online, &zero_net] {
        let PlatformLoad::Ready(bundle) =
            load_platform_catalog(&sync, &fs, Some(web), StorePlatform::Arcade, false, &never)
        else {
            panic!("expected Ready for partial Arcade");
        };
        assert_eq!(bundle.view.len(), 1);
    }
    assert_eq!(zero_net.call_count(), 0);
}

fn seed_desc_and_shots_fetcher(pair: &KeyPair, target: &crate::store::catalog::DescShardTarget) -> StubFetcher {
    let raw_shard = "kgb-desc\t1\t3ds\nI\t0004000000010200\t0\t\t\t\nT\t0\t3dsdb\ten\tLantern harbor tale.\n";
    let packed_shard = compress_to_vec_zlib(raw_shard.as_bytes(), 6);
    let empty_raw = "kgb-desc\t1\t3ds\n";
    let empty_z = compress_to_vec_zlib(empty_raw.as_bytes(), 6);
    let mut manifest = String::from("shard\traw_bytes\tz_bytes\tkeys\ttexts\tsha256\n");
    for idx in 0..SHARD_COUNT {
        if idx == usize::from(target.bucket) {
            writeln!(
                manifest,
                "{idx:02x}\t{}\t{}\t1\t1\t{}",
                raw_shard.len(),
                packed_shard.len(),
                sha_hex(&packed_shard)
            )
            .unwrap();
        } else {
            writeln!(manifest, "{idx:02x}\t{}\t{}\t0\t0\t{}", empty_raw.len(), empty_z.len(), sha_hex(&empty_z))
                .unwrap();
        }
    }

    let shots_3ds = "title\tfolder\tcount\n0004000000010200\tbase\t2\n";
    let shots_3ds_gz = pack_gzip(shots_3ds.as_bytes());
    let shots_dsi = "code\tfolder\tcount\ttitle\nK4GE\tdsiware\t1\t000480044B344745\n";
    let shots_dsi_gz = pack_gzip(shots_dsi.as_bytes());

    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700002000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         desc\t3ds\t{}\t{}\t{}\t1\tshards=256;max_raw=4096;max_z=4096;with_desc=1;with_shots=0\n\
         shots\t3ds\t{}\t{}\t{}\t1\tpacked_sha256={};path=shots/3ds.shots.tsv.gz\n\
         shots\tdsi\t{}\t{}\t{}\t1\tpacked_sha256={};path=shots/dsi.shots.tsv.gz\n",
        sha_hex(manifest.as_bytes()),
        raw_shard.len(),
        packed_shard.len(),
        sha_hex(shots_3ds.as_bytes()),
        shots_3ds.len(),
        shots_3ds_gz.len(),
        sha_hex(&shots_3ds_gz),
        sha_hex(shots_dsi.as_bytes()),
        shots_dsi.len(),
        shots_dsi_gz.len(),
        sha_hex(&shots_dsi_gz),
    );
    let store_sig = pair.sk.sign(store_idx.as_bytes(), None);

    let mut fetcher = StubFetcher::new();
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv"), store_idx.into_bytes());
    fetcher.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), store_sig.as_ref().to_vec());
    fetcher.set(format!("{EXTRAS_BASE}/desc/3ds/manifest.tsv"), manifest.into_bytes());
    fetcher.set(format!("{EXTRAS_BASE}/desc/3ds/{}", target.filename), packed_shard);
    fetcher.set(format!("{EXTRAS_BASE}/shots/3ds.shots.tsv.gz"), shots_3ds_gz);
    fetcher.set(format!("{EXTRAS_BASE}/shots/dsi.shots.tsv.gz"), shots_dsi_gz);
    fetcher
}

#[test]
fn description_and_dual_screen_shot_loaders_use_cache_and_platform_layouts() {
    let fs = MockFs::new();
    let extras_pair = KeyPair::from_seed(Seed::new([0x42; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x43; Seed::BYTES]));
    let sync = make_sync(Some(&extras_pair), &retro_pair);
    let never = || false;
    let target = resolve_desc_shard(StorePlatform::ThreeDs, "0004000000010200", Some("CTR-P-ABCE"), None).unwrap();
    let fetcher = seed_desc_and_shots_fetcher(&extras_pair, &target);

    let (id, prod) = ("0004000000010200", Some("CTR-P-ABCE"));
    let zero_net = StubFetcher::new();
    for web in [&fetcher, &zero_net] {
        let mut ram = ShardCache::new();
        let DescOutcome::Found(entry) =
            load_description(&sync, &fs, web, &mut ram, StorePlatform::ThreeDs, id, prod, &never)
        else {
            panic!("expected description");
        };
        assert_eq!(entry.description.unwrap().text, "Lantern harbor tale.");
    }
    assert_eq!(zero_net.call_count(), 0);

    let ShotsOutcome::Ready(ctr) =
        load_game_shots(&sync, &fs, &fetcher, StorePlatform::ThreeDs, id, None, None, RetroMedia::default(), &never)
    else {
        panic!("expected 3DS shots");
    };
    assert_eq!(ctr.len(), 2);
    assert!(ctr.iter().all(|shot| shot.layout == ShotLayout::Ctr));

    let ShotsOutcome::Ready(ds) = load_game_shots(
        &sync,
        &fs,
        &fetcher,
        StorePlatform::DsAndDsi,
        "000480044B344745",
        Some("K4GE"),
        None,
        RetroMedia::default(),
        &never,
    ) else {
        panic!("expected DS shots");
    };
    assert_eq!(ds.len(), 1);
    assert_eq!(ds[0].layout, ShotLayout::Ds);
}

#[test]
fn stop_on_reflects_atomic_flag_and_cancels_platform_load() {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::super::sync::loader::stop_on;

    let flag = AtomicBool::new(false);
    let state = crate::state::State::new(crate::config::Settings::default());
    let check = stop_on(&flag, Some(state.as_ref()));
    assert!(!check());
    state.begin_closing();
    assert!(check());
    state.reopen();
    assert!(!check());
    flag.store(true, Ordering::Release);
    assert!(check());

    let fs = MockFs::new();
    let sync = StoreSync::new(StoreSources::production(), StoreCacheFs::default());
    let fetcher = StubFetcher::new();
    let outcome = load_platform_catalog(&sync, &fs, Some(&fetcher), StorePlatform::Gba, true, &check);
    assert!(matches!(outcome, PlatformLoad::Cancelled));
    assert_eq!(fetcher.call_count(), 0);
}
