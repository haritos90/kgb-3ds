//! Regression tests for keys, multi-table joins, cancellation, and offline errors.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Mutex;

use ed25519_compact::{KeyPair, Seed};
use miniz_oxide::deflate::{compress_to_vec, compress_to_vec_zlib};
use sha2::{Digest, Sha256};

use super::super::super::extras::shard::{SHARD_COUNT, ShardCache, shard_bucket, shard_filename};
use super::super::cache_fs::StoreCacheFs;
use super::super::sync::loader::{
    DescOutcome, PlatformLoad, ShotsOutcome, load_description, load_game_shots, load_platform_catalog,
};
use super::super::sync::{EXTRAS_BASE_URL, RETRO_BASE_URL, StoreFetcher, StoreSources, StoreSync, SyncError};
use super::super::{RetroMedia, StorePlatform};
use super::mock::MockFs;
use crate::bytes::hex;
use crate::homebrew::fetch::FetchError;
use crate::signature::{EXTRAS_KEY, GAMES_KEY, RETRO_KEY};

const SAMPLE_COMMIT: &str = "657f94d9c57ffab3fd653d11ac0364120f9ddb35";
const EXTRAS_BASE: &str = "https://example.org/extras";
const RETRO_BASE: &str = "https://example.org/retro";

struct MapFetcher {
    replies: HashMap<String, Result<Vec<u8>, FetchError>>,
    calls: Mutex<Vec<String>>,
}

impl MapFetcher {
    fn new() -> MapFetcher {
        MapFetcher { replies: HashMap::new(), calls: Mutex::new(Vec::new()) }
    }

    fn set(&mut self, url: impl Into<String>, body: Vec<u8>) {
        self.replies.insert(url.into(), Ok(body));
    }

    fn set_err(&mut self, url: impl Into<String>, err: FetchError) {
        self.replies.insert(url.into(), Err(err));
    }

    fn call_count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn clear_calls(&self) {
        self.calls.lock().unwrap().clear();
    }
}

impl StoreFetcher for MapFetcher {
    fn fetch_capped(&self, url: &str, max_bytes: usize, stop: &dyn Fn() -> bool) -> Result<Vec<u8>, SyncError> {
        if stop() {
            return Err(SyncError::Cancelled);
        }
        self.calls.lock().unwrap().push(url.to_string());
        match self.replies.get(url) {
            Some(Ok(body)) if body.len() > max_bytes => Err(SyncError::TooLarge),
            Some(Ok(body)) => Ok(body.clone()),
            Some(Err(FetchError::NoNetwork)) => Err(SyncError::Network(Box::new(FetchError::NoNetwork))),
            Some(Err(_)) => Err(SyncError::HttpStatus(500)),
            None => Err(SyncError::HttpStatus(404)),
        }
    }
}

fn sha_hex(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes)).to_ascii_lowercase()
}

fn pack_gzip(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1F, 0x8B, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0xFF];
    out.extend_from_slice(&compress_to_vec(raw, 6));
    out.extend_from_slice(&crc32fast::hash(raw).to_le_bytes());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out
}

fn manifest_with_shards(platform: &str, entries: &[(u8, &str, &[u8])]) -> Vec<u8> {
    let empty_raw = format!("kgb-desc\t1\t{platform}\n");
    let empty_z = compress_to_vec_zlib(empty_raw.as_bytes(), 6);
    let mut out = String::from("shard\traw_bytes\tz_bytes\tkeys\ttexts\tsha256\n");
    for idx in 0..SHARD_COUNT {
        if let Some(&(_, raw, packed)) = entries.iter().find(|&&(bucket, _, _)| usize::from(bucket) == idx) {
            let keys = raw.lines().filter(|line| line.starts_with("I\t")).count();
            let texts = raw.lines().filter(|line| line.starts_with("T\t")).count();
            writeln!(out, "{idx:02x}\t{}\t{}\t{keys}\t{texts}\t{}", raw.len(), packed.len(), sha_hex(packed)).unwrap();
        } else {
            writeln!(out, "{idx:02x}\t{}\t{}\t0\t0\t{}", empty_raw.len(), empty_z.len(), sha_hex(&empty_z)).unwrap();
        }
    }
    out.into_bytes()
}

fn manifest_with_shard(platform: &str, bucket: u8, raw: &str, packed: &[u8]) -> Vec<u8> {
    manifest_with_shards(platform, &[(bucket, raw, packed)])
}

#[test]
fn production_sources_pin_extras_and_retro_keys_and_unkeyed_extras_fail_closed() {
    let prod = StoreSources::production();
    assert_eq!(prod.extras_base_url, EXTRAS_BASE_URL);
    assert_eq!(prod.extras_base_url, "https://raw.githubusercontent.com/haritos90/kgb-store-extras/main");
    assert_eq!(prod.retro_base_url, RETRO_BASE_URL);
    assert_eq!(prod.extras_pubkey, Some(EXTRAS_KEY.0));
    assert_eq!(prod.retro_pubkey, RETRO_KEY.0);
    assert_ne!(prod.extras_pubkey, Some(GAMES_KEY.0));
    assert_ne!(prod.extras_pubkey, Some(RETRO_KEY.0));
    assert_ne!(prod.retro_pubkey, GAMES_KEY.0);

    // Explicit unkeyed extras fail closed with zero network requests.
    let fs = MockFs::new();
    let unkeyed = StoreSync::new(StoreSources::with_keys(None, RETRO_KEY.0), StoreCacheFs::default());
    let fetcher = MapFetcher::new();
    let never = || false;
    assert!(matches!(unkeyed.refresh_index(&fs, &fetcher, &never), Err(SyncError::NotPublished)));
    assert!(unkeyed.load_cached_index(&fs).unwrap().is_none());
    assert!(unkeyed.pinned_retro_index_sha256(&fs).unwrap().is_none());
    assert_eq!(fetcher.call_count(), 0);

    // Retro tables still sync cleanly when extras_pubkey is None.
    let retro_pair = KeyPair::from_seed(Seed::new([0x51; Seed::BYTES]));
    let retro_sync = StoreSync::new(StoreSources::with_keys(None, *retro_pair.pk), StoreCacheFs::default());
    let gba_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\ngba-1\tCobalt Drift\tUSA\t2004\tHarbor\t0\n";
    let gba_gz = pack_gzip(gba_tsv.as_bytes());
    let idx = format!(
        "table\trows\tsha256\tbytes\tpacked\ngba\t1\t{}\t{}\t{}\n",
        sha_hex(gba_tsv.as_bytes()),
        gba_tsv.len(),
        gba_gz.len()
    );
    let sig = retro_pair.sk.sign(idx.as_bytes(), None);
    let mut net = MapFetcher::new();
    net.set(format!("{RETRO_BASE_URL}/tables/index.tsv"), idx.into_bytes());
    net.set(format!("{RETRO_BASE_URL}/tables/index.tsv.sig"), sig.as_ref().to_vec());
    net.set(format!("{RETRO_BASE_URL}/tables/gba.tsv.gz"), gba_gz);
    let PlatformLoad::Ready(bundle) =
        load_platform_catalog(&retro_sync, &fs, Some(&net), StorePlatform::Gba, true, &never)
    else {
        panic!("expected Ready retro bundle when extras key is None");
    };
    assert_eq!(bundle.view.len(), 1);
    assert!(net.calls.lock().unwrap().iter().all(|url| url.starts_with(RETRO_BASE_URL)));
}

#[test]
fn multi_table_ranks_and_shard_candidates_fall_back_across_sub_platforms() {
    let fs = MockFs::new();
    let extras_pair = KeyPair::from_seed(Seed::new([0x61; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x62; Seed::BYTES]));
    let sync = StoreSync::new(
        StoreSources {
            extras_base_url: EXTRAS_BASE.into(),
            retro_base_url: RETRO_BASE.into(),
            extras_pubkey: Some(*extras_pair.pk),
            retro_pubkey: *retro_pair.pk,
        },
        StoreCacheFs::default(),
    );
    let never = || false;

    let nes_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\nnes-1\tPixel Trail\tUSA\t1988\tHarbor\t0\n";
    let fds_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\nfds-1\tDisk Voyage\tJPN\t1987\tHarbor\t0\n";
    let nes_gz = pack_gzip(nes_tsv.as_bytes());
    let fds_gz = pack_gzip(fds_tsv.as_bytes());
    let retro_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\nfds\t1\t{}\t{}\t{}\nnes\t1\t{}\t{}\t{}\n",
        sha_hex(fds_tsv.as_bytes()),
        fds_tsv.len(),
        fds_gz.len(),
        sha_hex(nes_tsv.as_bytes()),
        nes_tsv.len(),
        nes_gz.len(),
    );
    let retro_sig = retro_pair.sk.sign(retro_idx.as_bytes(), None);

    let nes_ranks = "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\nnes-1\t2\t88\t100\t10\t100\t120\t0\n";
    let fds_ranks = "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\nfds-1\t1\t94\t200\t20\t250\t140\t0\n";
    let nes_ranks_gz = pack_gzip(nes_ranks.as_bytes());
    let fds_ranks_gz = pack_gzip(fds_ranks.as_bytes());

    let fds_bucket = shard_bucket("fds-1");
    let nes_empty_raw = "kgb-desc\t1\tnes\n";
    let nes_empty_z = compress_to_vec_zlib(nes_empty_raw.as_bytes(), 6);
    let nes_man = manifest_with_shard("nes", fds_bucket, nes_empty_raw, &nes_empty_z);
    let fds_shard_raw = "kgb-desc\t1\tfds\nI\tfds-1\t0\t\t\t\nT\t0\tmanual\ten\tDisk system classic.\n";
    let fds_shard_z = compress_to_vec_zlib(fds_shard_raw.as_bytes(), 6);
    let fds_man = manifest_with_shard("fds", fds_bucket, fds_shard_raw, &fds_shard_z);

    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700002000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         desc\tfds\t{}\t{}\t{}\t1\tshards=256;max_raw=4096;max_z=4096;with_desc=1;with_shots=0\n\
         desc\tnes\t{}\t{}\t{}\t0\tshards=256;max_raw=4096;max_z=4096;with_desc=0;with_shots=0\n\
         ranks\tfds\t{}\t{}\t{}\t1\tpacked_sha256={};path=ranks/fds.ranks.tsv.gz\n\
         ranks\tnes\t{}\t{}\t{}\t1\tpacked_sha256={};path=ranks/nes.ranks.tsv.gz\n",
        sha_hex(&fds_man),
        fds_shard_raw.len(),
        fds_shard_z.len(),
        sha_hex(&nes_man),
        nes_empty_raw.len(),
        nes_empty_z.len(),
        sha_hex(fds_ranks.as_bytes()),
        fds_ranks.len(),
        fds_ranks_gz.len(),
        sha_hex(&fds_ranks_gz),
        sha_hex(nes_ranks.as_bytes()),
        nes_ranks.len(),
        nes_ranks_gz.len(),
        sha_hex(&nes_ranks_gz),
    );
    let store_sig = extras_pair.sk.sign(store_idx.as_bytes(), None);

    let mut net = MapFetcher::new();
    net.set(format!("{EXTRAS_BASE}/store.index.tsv"), store_idx.into_bytes());
    net.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), store_sig.as_ref().to_vec());
    net.set(format!("{EXTRAS_BASE}/ranks/nes.ranks.tsv.gz"), nes_ranks_gz);
    net.set(format!("{EXTRAS_BASE}/ranks/fds.ranks.tsv.gz"), fds_ranks_gz);
    net.set(format!("{EXTRAS_BASE}/desc/nes/manifest.tsv"), nes_man);
    net.set(format!("{EXTRAS_BASE}/desc/nes/{}", shard_filename(fds_bucket)), nes_empty_z);
    net.set(format!("{EXTRAS_BASE}/desc/fds/manifest.tsv"), fds_man);
    net.set(format!("{EXTRAS_BASE}/desc/fds/{}", shard_filename(fds_bucket)), fds_shard_z);
    net.set(format!("{RETRO_BASE}/tables/index.tsv"), retro_idx.into_bytes());
    net.set(format!("{RETRO_BASE}/tables/index.tsv.sig"), retro_sig.as_ref().to_vec());
    net.set(format!("{RETRO_BASE}/tables/nes.tsv.gz"), nes_gz);
    net.set(format!("{RETRO_BASE}/tables/fds.tsv.gz"), fds_gz);

    // Caching FDS first still auto-fetches missing NES table for NES.
    let PlatformLoad::Ready(fds_only) =
        load_platform_catalog(&sync, &fs, Some(&net), StorePlatform::Fds, false, &never)
    else {
        panic!("expected Ready FDS bundle");
    };
    assert_eq!(fds_only.view.len(), 1);
    let PlatformLoad::Ready(bundle) = load_platform_catalog(&sync, &fs, Some(&net), StorePlatform::Nes, false, &never)
    else {
        panic!("expected Ready NES+FDS bundle");
    };
    assert_eq!(bundle.view.len(), 2);
    // Both sub-platform ranks join onto the merged NES+FDS view.
    let nes_row = bundle.view.iter().find(|entry| entry.key() == "nes-1").unwrap();
    let fds_row = bundle.view.iter().find(|entry| entry.key() == "fds-1").unwrap();
    assert_eq!(nes_row.pop_rank(), Some(2));
    assert_eq!(fds_row.pop_rank(), Some(1));
    assert_eq!(fds_row.rating_tenths(), Some(94));

    // Description lookup falls back from desc/nes to desc/fds on miss.
    let mut ram = ShardCache::new();
    let DescOutcome::Found(entry) =
        load_description(&sync, &fs, &net, &mut ram, StorePlatform::Nes, "fds-1", None, &never)
    else {
        panic!("expected FDS shard description via NES candidate fallback");
    };
    assert_eq!(entry.description.unwrap().text, "Disk system classic.");
}

#[test]
fn shots_and_desc_fallback_propagate_offline_errors() {
    let fs = MockFs::new();
    let extras_pair = KeyPair::from_seed(Seed::new([0x63; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x64; Seed::BYTES]));
    let sync = StoreSync::new(
        StoreSources {
            extras_base_url: EXTRAS_BASE.into(),
            retro_base_url: RETRO_BASE.into(),
            extras_pubkey: Some(*extras_pair.pk),
            retro_pubkey: *retro_pair.pk,
        },
        StoreCacheFs::default(),
    );
    let never = || false;

    let prod_bucket = shard_bucket("ABC");
    let raw_empty = "kgb-desc\t1\t3ds\n";
    let empty_z = compress_to_vec_zlib(raw_empty.as_bytes(), 6);
    let manifest = manifest_with_shard("3ds", prod_bucket, raw_empty, &empty_z);
    let shots_tsv = "title\tfolder\tcount\n0004000000010200\tbase\t1\n";
    let shots_gz = pack_gzip(shots_tsv.as_bytes());
    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700003000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         desc\t3ds\t{}\t{}\t{}\t0\tshards=256;max_raw=4096;max_z=4096;with_desc=0;with_shots=0\n\
         shots\t3ds\t{}\t{}\t{}\t1\tpacked_sha256={};path=shots/3ds.shots.tsv.gz\n",
        sha_hex(&manifest),
        raw_empty.len(),
        empty_z.len(),
        sha_hex(shots_tsv.as_bytes()),
        shots_tsv.len(),
        shots_gz.len(),
        sha_hex(&shots_gz),
    );
    let sig = extras_pair.sk.sign(store_idx.as_bytes(), None);
    let mut seed_net = MapFetcher::new();
    seed_net.set(format!("{EXTRAS_BASE}/store.index.tsv"), store_idx.into_bytes());
    seed_net.set(format!("{EXTRAS_BASE}/store.index.tsv.sig"), sig.as_ref().to_vec());
    seed_net.set(format!("{EXTRAS_BASE}/desc/3ds/manifest.tsv"), manifest);
    seed_net.set(format!("{EXTRAS_BASE}/desc/3ds/{}", shard_filename(prod_bucket)), empty_z);
    // Cache index, manifest, and product shard only.
    sync.refresh_index(&fs, &seed_net, &never).unwrap();
    let idx = sync.load_cached_index(&fs).unwrap().unwrap();
    sync.ensure_shard_manifest(&fs, &seed_net, &idx, "3ds", &never).unwrap();
    let mut ram = ShardCache::new();
    assert!(sync.ensure_desc_shard(&fs, &seed_net, &mut ram, &idx, "3ds", "ABC", &never).unwrap().is_none());

    let mut offline = MapFetcher::new();
    let id_bucket = shard_bucket("0004000000010200");
    assert_ne!(prod_bucket, id_bucket);
    offline.set_err(format!("{EXTRAS_BASE}/desc/3ds/{}", shard_filename(id_bucket)), FetchError::NoNetwork);
    offline.set_err(format!("{EXTRAS_BASE}/shots/3ds.shots.tsv.gz"), FetchError::NoNetwork);

    // Fallback description shard offline propagates Offline instead of Missing.
    let desc = load_description(
        &sync,
        &fs,
        &offline,
        &mut ram,
        StorePlatform::ThreeDs,
        "0004000000010200",
        Some("CTR-P-ABCE"),
        &never,
    );
    assert_eq!(desc, DescOutcome::Offline);

    // Uncached shots table while offline propagates Offline instead of Ready([]).
    let shots = load_game_shots(
        &sync,
        &fs,
        &offline,
        StorePlatform::ThreeDs,
        "0004000000010200",
        None,
        None,
        RetroMedia::default(),
        &never,
    );
    assert_eq!(shots, ShotsOutcome::Offline);
}

fn is_shard_url(url: &str) -> bool {
    std::path::Path::new(url).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("z"))
}

fn seed_real_wire_shards(extras_pair: &KeyPair) -> MapFetcher {
    // 3DS stem bucket 34.z stores canonical 16-hex Title ID row.
    let raw_3ds_34 =
        "kgb-desc\t1\t3ds\nI\t00040000000FC500\t0\tbase\t3\t\nT\t0\t3dsdb\ten\tCrystal Quest skyward journey.\n";
    let z_3ds_34 = compress_to_vec_zlib(raw_3ds_34.as_bytes(), 6);
    // DSiWare 16-hex Title ID lives in desc/3ds bucket 00.z.
    let raw_3ds_00 =
        "kgb-desc\t1\t3ds\nI\t000480044B39444A\t0\tdsiware\t2\t\nT\t0\t3dsdb\ten\tHarbor Grid puzzle run.\n";
    let z_3ds_00 = compress_to_vec_zlib(raw_3ds_00.as_bytes(), 6);
    // Empty bucket 48.z exercises fallback to Title ID bucket 2c.z.
    let raw_3ds_48 = "kgb-desc\t1\t3ds\n";
    let z_3ds_48 = compress_to_vec_zlib(raw_3ds_48.as_bytes(), 6);
    let raw_3ds_2c = "kgb-desc\t1\t3ds\nI\t0004000000010200\t0\t\t\t\nT\t0\t3dsdb\ten\tFallback canyon tale.\n";
    let z_3ds_2c = compress_to_vec_zlib(raw_3ds_2c.as_bytes(), 6);
    let man_3ds = manifest_with_shards(
        "3ds",
        &[
            (0x00, raw_3ds_00, &z_3ds_00),
            (0x2C, raw_3ds_2c, &z_3ds_2c),
            (0x34, raw_3ds_34, &z_3ds_34),
            (0x48, raw_3ds_48, &z_3ds_48),
        ],
    );

    // Real dsi and nds shards store 4-char uppercase codes.
    let raw_dsi_00 =
        "kgb-desc\t1\tdsi\nI\tK9DJ\t0\tdsiware\t2\t000480044B39444A\nT\t0\tgametdb\ten\tClockwork Maze sprint.\n";
    let z_dsi_00 = compress_to_vec_zlib(raw_dsi_00.as_bytes(), 6);
    let man_dsi = manifest_with_shard("dsi", 0x00, raw_dsi_00, &z_dsi_00);
    let raw_nds_00 = "kgb-desc\t1\tnds\nI\tARGE\t0\t\t\t\nT\t0\tgametdb\ten\tStarlight Relay adventure.\n";
    let z_nds_00 = compress_to_vec_zlib(raw_nds_00.as_bytes(), 6);
    let man_nds = manifest_with_shard("nds", 0x00, raw_nds_00, &z_nds_00);

    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700004000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         desc\t3ds\t{}\t{}\t{}\t3\tshards=256;max_raw=4096;max_z=4096;with_desc=3;with_shots=2\n\
         desc\tdsi\t{}\t{}\t{}\t1\tshards=256;max_raw=4096;max_z=4096;with_desc=1;with_shots=1\n\
         desc\tnds\t{}\t{}\t{}\t1\tshards=256;max_raw=4096;max_z=4096;with_desc=1;with_shots=0\n",
        sha_hex(&man_3ds),
        raw_3ds_34.len(),
        z_3ds_34.len(),
        sha_hex(&man_dsi),
        raw_dsi_00.len(),
        z_dsi_00.len(),
        sha_hex(&man_nds),
        raw_nds_00.len(),
        z_nds_00.len(),
    );
    let sig = extras_pair.sk.sign(store_idx.as_bytes(), None);
    let mut net = MapFetcher::new();
    for (rel, body) in [
        ("store.index.tsv", store_idx.into_bytes()),
        ("store.index.tsv.sig", sig.as_ref().to_vec()),
        ("desc/3ds/manifest.tsv", man_3ds),
        ("desc/3ds/00.z", z_3ds_00),
        ("desc/3ds/2c.z", z_3ds_2c),
        ("desc/3ds/34.z", z_3ds_34),
        ("desc/3ds/48.z", z_3ds_48),
        ("desc/dsi/manifest.tsv", man_dsi),
        ("desc/dsi/00.z", z_dsi_00),
        ("desc/nds/manifest.tsv", man_nds),
        ("desc/nds/00.z", z_nds_00),
    ] {
        net.set(format!("{EXTRAS_BASE}/{rel}"), body);
    }
    net
}

#[test]
fn real_wire_shards_resolve_3ds_dsi_and_nds_in_one_fetch() {
    let fs = MockFs::new();
    let extras_pair = KeyPair::from_seed(Seed::new([0x65; Seed::BYTES]));
    let retro_pair = KeyPair::from_seed(Seed::new([0x66; Seed::BYTES]));
    let sync = StoreSync::new(
        StoreSources {
            extras_base_url: EXTRAS_BASE.into(),
            retro_base_url: RETRO_BASE.into(),
            extras_pubkey: Some(*extras_pair.pk),
            retro_pubkey: *retro_pair.pk,
        },
        StoreCacheFs::default(),
    );
    let never = || false;
    let net = seed_real_wire_shards(&extras_pair);

    let mut ram = ShardCache::new();
    let cases = [
        (
            StorePlatform::ThreeDs,
            "00040000000FC500",
            Some("CTR-P-BTRE"),
            "Crystal Quest skyward journey.",
            &["desc/3ds/34.z"][..],
        ),
        (
            StorePlatform::DsAndDsi,
            "000480044B39444A",
            Some("TWL-N-K9DJ"),
            "Harbor Grid puzzle run.",
            &["desc/3ds/00.z"][..],
        ),
        (StorePlatform::DsAndDsi, "k9dj", None, "Clockwork Maze sprint.", &["desc/dsi/00.z"][..]),
        (StorePlatform::DsAndDsi, "arge", None, "Starlight Relay adventure.", &["desc/nds/00.z"][..]),
        (
            StorePlatform::ThreeDs,
            "0004000000010200",
            Some("CTR-P-ABCE"),
            "Fallback canyon tale.",
            &["desc/3ds/48.z", "desc/3ds/2c.z"][..],
        ),
    ];
    for (plat, key, prod, want_text, want_shards) in cases {
        net.clear_calls();
        let DescOutcome::Found(entry) = load_description(&sync, &fs, &net, &mut ram, plat, key, prod, &never) else {
            panic!("expected hit for {key}");
        };
        assert_eq!(entry.description.unwrap().text, want_text);
        let got: Vec<String> = net.calls().into_iter().filter(|url| is_shard_url(url)).collect();
        let expected: Vec<String> = want_shards.iter().map(|rel| format!("{EXTRAS_BASE}/{rel}")).collect();
        assert_eq!(got, expected, "shard fetches for {key}");
    }

    // Direct ensure_desc_shard hits cached dsi and nds shards.
    net.clear_calls();
    let idx = sync.load_cached_index(&fs).unwrap().unwrap();
    assert_eq!(sync.ensure_desc_shard(&fs, &net, &mut ram, &idx, "dsi", "k9dj", &never).unwrap().unwrap().key, "K9DJ");
    assert_eq!(sync.ensure_desc_shard(&fs, &net, &mut ram, &idx, "nds", "arge", &never).unwrap().unwrap().key, "ARGE");
    assert!(net.calls().is_empty());
}
