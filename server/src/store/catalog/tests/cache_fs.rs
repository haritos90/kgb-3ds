//! Tests for `StoreCacheFs`, atomic I/O and shard LRU.

use std::fmt::Write;
use std::io;

use miniz_oxide::deflate::compress_to_vec_zlib;
use sha2::{Digest, Sha256};

use super::super::super::extras::shard::{MAX_SHARD_COMPRESSED_BYTES, ShardCache};
use super::super::cache_fs::{
    DEFAULT_CACHE_ROOT, SHARD_CACHE_BUDGET, StoreCacheFs, is_valid_bucket_hex, is_valid_platform_key, is_valid_slug,
    read_bounded, remove_if_exists, write_atomic,
};
use super::super::{BookmarkKey, Bookmarks};
use super::mock::MockFs;

fn make_shard_bytes(platform: &str, bucket: u8, pad_seed: usize) -> Vec<u8> {
    let chunk_max = 3_500usize;
    let rows = pad_seed.div_ceil(chunk_max).max(1);
    let mut text = format!("kgb-desc\t1\t{platform}\n");
    for row in 0..rows {
        writeln!(text, "I\t00040000{row:04X}{bucket:04X}\t{row}\t\t\t").unwrap();
    }
    let mut state = (u64::from(bucket) + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (pad_seed as u64);
    let mut remaining = pad_seed;
    for row in 0..rows {
        let take = remaining.min(chunk_max);
        remaining -= take;
        write!(text, "T\t{row}\t3dsdb\ten\tEntry ").unwrap();
        // Deterministic incompressible ASCII filler so compressed size scales predictably.
        for _ in 0..take {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            let byte = b'a' + ((state >> 33) as u8 % 26);
            text.push(byte as char);
        }
        text.push('\n');
    }
    compress_to_vec_zlib(text.as_bytes(), 1)
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

#[test]
fn cache_root_and_path_builders_validate_strictly_and_block_traversal() {
    let default = StoreCacheFs::default();
    assert_eq!(default.root(), DEFAULT_CACHE_ROOT);
    assert_eq!(default.shard_budget(), SHARD_CACHE_BUDGET);

    let cache = StoreCacheFs::new("/3ds/kgb/store").unwrap();
    assert_eq!(cache.index_path(), "/3ds/kgb/store/store.index.signed");
    assert_eq!(cache.retro_index_path(), "/3ds/kgb/store/retro/index.signed");
    assert_eq!(cache.retro_ranks_index_path(), "/3ds/kgb/store/retro/ranks.index.signed");
    assert_eq!(cache.retro_table_path("gba").as_deref(), Some("/3ds/kgb/store/retro/gba.tsv.gz"));
    assert_eq!(cache.retro_table_path("gba-hacks").as_deref(), Some("/3ds/kgb/store/retro/gba-hacks.tsv.gz"));
    assert_eq!(cache.ranks_path("snes").as_deref(), Some("/3ds/kgb/store/ranks/snes.ranks.tsv.gz"));
    assert_eq!(cache.retro_ranks_path("snes").as_deref(), Some("/3ds/kgb/store/ranks/retro/snes.ranks.tsv.gz"));
    assert_eq!(cache.collections_path(), "/3ds/kgb/store/collections.tsv.gz");
    assert_eq!(cache.shots_path("3ds").as_deref(), Some("/3ds/kgb/store/shots/3ds.shots.tsv.gz"));
    assert_eq!(cache.shard_manifest_path("nds").as_deref(), Some("/3ds/kgb/store/desc/nds/manifest.tsv"));
    assert_eq!(cache.shard_path("3ds", "0a").as_deref(), Some("/3ds/kgb/store/desc/3ds/0a.z"));
    assert_eq!(cache.shard_path("3ds", "ff").as_deref(), Some("/3ds/kgb/store/desc/3ds/ff.z"));
    assert_eq!(cache.bookmarks_path(), "/3ds/kgb/store/bookmarks.txt");
    assert_eq!(cache.custom_collection_path("top-rpgs").as_deref(), Some("/3ds/kgb/store/custom/top-rpgs.tsv"));

    // Trailing slash on a valid root normalizes cleanly.
    assert_eq!(StoreCacheFs::new("/cache/store/").unwrap().root(), "/cache/store");

    // Invalid roots are refused.
    for bad_root in ["", "/", "///", "3ds/kgb/store", "/3ds/../etc", "/3ds/./store", "/3ds//store", "/3ds/a\\b"] {
        assert_eq!(StoreCacheFs::new(bad_root).unwrap_err().kind(), io::ErrorKind::InvalidInput, "{bad_root:?}");
    }

    // Traversal and bad characters in keys are rejected.
    for bad_sys in ["", "..", "../gba", "gba/x", "gba\\x", "GBA", "gba_1", "-gba", "gba-", "a.b", "gba\x00"] {
        assert!(!is_valid_platform_key(bad_sys), "{bad_sys:?}");
        assert_eq!(cache.retro_table_path(bad_sys), None);
        assert_eq!(cache.ranks_path(bad_sys), None);
        assert_eq!(cache.retro_ranks_path(bad_sys), None);
        assert_eq!(cache.shots_path(bad_sys), None);
        assert_eq!(cache.shard_manifest_path(bad_sys), None);
        assert_eq!(cache.shard_path(bad_sys, "00"), None);
    }
    for bad_bucket in ["", "0", "000", "0A", "FF", "..", "g0", "/a", "a/"] {
        assert!(!is_valid_bucket_hex(bad_bucket), "{bad_bucket:?}");
        assert_eq!(cache.shard_path("3ds", bad_bucket), None);
    }
    for bad_slug in ["", "..", "../feed", "a/b", "MyFeed", "a_b", "-lead", "tail-", "feed.tsv"] {
        assert!(!is_valid_slug(bad_slug), "{bad_slug:?}");
        assert_eq!(cache.custom_collection_path(bad_slug), None);
    }
}

#[test]
fn read_bounded_rejects_oversized_before_allocating_and_write_atomic_cleans_part() {
    let fs = MockFs::new();
    assert_eq!(read_bounded(&fs, "/3ds/kgb/store/missing.bin", 128).unwrap(), None);

    // 1 GiB virtual file fails without calling read_at.
    fs.seed_oversized("/3ds/kgb/store/huge.bin", 1 << 30);
    let err = read_bounded(&fs, "/3ds/kgb/store/huge.bin", 4096).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::FileTooLarge);

    // Path traversal is rejected before touching Fs.
    fs.reset_counts();
    assert_eq!(read_bounded(&fs, "/3ds/../secret", 1024).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert_eq!(write_atomic(&fs, "/3ds/../secret", b"x").unwrap_err().kind(), io::ErrorKind::InvalidInput);
    assert_eq!(fs.read_count(), 0);

    // Atomic write creates missing parents and overwrites existing files cleanly.
    let target = "/3ds/kgb/store/nested/data.bin";
    write_atomic(&fs, target, b"first").unwrap();
    assert_eq!(read_bounded(&fs, target, 16).unwrap().as_deref(), Some(b"first".as_slice()));
    write_atomic(&fs, target, b"second").unwrap();
    assert_eq!(read_bounded(&fs, target, 16).unwrap().as_deref(), Some(b"second".as_slice()));
    assert_eq!(fs.all_files(), vec![target.to_string()]);

    // Failed write removes part file and keeps old data.
    fs.fail_writes_ending(Some("-part"), false);
    assert!(write_atomic(&fs, target, b"broken").is_err());
    fs.fail_writes_ending(None, false);
    assert_eq!(read_bounded(&fs, target, 16).unwrap().as_deref(), Some(b"second".as_slice()));
    assert_eq!(fs.all_files(), vec![target.to_string()]);

    // Failed finish also removes its part file.
    fs.fail_writes_ending(Some("-part"), true);
    assert!(write_atomic(&fs, target, b"broken2").is_err());
    fs.fail_writes_ending(None, false);
    assert_eq!(fs.all_files(), vec![target.to_string()]);

    // Failed rename restores old file and removes part file.
    fs.fail_rename_to(Some(target));
    assert!(write_atomic(&fs, target, b"third").is_err());
    fs.fail_rename_to(None);
    assert_eq!(read_bounded(&fs, target, 16).unwrap().as_deref(), Some(b"second".as_slice()));
    assert_eq!(fs.all_files(), vec![target.to_string()]);

    remove_if_exists(&fs, target).unwrap();
    remove_if_exists(&fs, target).unwrap();
    assert_eq!(read_bounded(&fs, target, 16).unwrap(), None);
}

#[test]
fn bookmarks_save_load_and_import_legacy_play_later_seamlessly() {
    let fs = MockFs::new();
    let cache = StoreCacheFs::new("/3ds/kgb/store").unwrap();
    let legacy = "/3ds/kgb/play-later.txt";

    // Empty when neither bookmarks nor legacy file exists.
    assert!(cache.load_bookmarks(&fs, Some(legacy)).unwrap().is_empty());

    // Imports legacy Title IDs when bookmarks.txt is absent.
    let legacy_text = "0004000000010000\t1700000000\tCobalt Drift\n0004000000020000\n";
    fs.seed_file(legacy, legacy_text.as_bytes());
    let imported = cache.load_bookmarks(&fs, Some(legacy)).unwrap();
    assert_eq!(imported.len(), 2);
    assert!(imported.contains(&BookmarkKey::new("3ds", "0004000000010000").unwrap()));
    assert!(imported.contains(&BookmarkKey::new("3ds", "0004000000020000").unwrap()));

    // Once bookmarks.txt exists, it takes precedence over legacy play-later.txt.
    let mut updated = Bookmarks::new();
    updated.add(BookmarkKey::new("gba", "bpee").unwrap()).unwrap();
    cache.save_bookmarks(&fs, &updated).unwrap();
    let loaded = cache.load_bookmarks(&fs, Some(legacy)).unwrap();
    assert_eq!(loaded, updated);

    // Traversal in legacy path is rejected cleanly.
    assert_eq!(cache.load_bookmarks(&fs, Some("/3ds/../bad")).unwrap_err().kind(), io::ErrorKind::InvalidInput);
}

#[test]
fn shard_cache_verifies_sha256_purges_corrupt_files_and_evicts_lru_on_sd() {
    let fs = MockFs::new();
    let shard_a = make_shard_bytes("3ds", 0x01, 400);
    let shard_b = make_shard_bytes("3ds", 0x02, 400);
    let shard_c = make_shard_bytes("nds", 0x03, 400);
    assert!(shard_a.len() <= MAX_SHARD_COMPRESSED_BYTES);

    // Budget holds two shards, forcing LRU eviction on third.
    let budget = shard_a.len() + shard_b.len() + 16;
    let cache = StoreCacheFs::with_shard_budget("/3ds/kgb/store", budget).unwrap();
    let mut ram = ShardCache::new();

    cache.put_shard(&fs, &mut ram, "3ds", 0x01, &shard_a).unwrap();
    cache.put_shard(&fs, &mut ram, "3ds", 0x02, &shard_b).unwrap();
    assert!(fs.exists(&cache.shard_path("3ds", "01").unwrap()));
    assert!(fs.exists(&cache.shard_path("3ds", "02").unwrap()));

    // RAM hit avoids touching SD.
    fs.reset_counts();
    let ram_hit = cache.load_shard(&fs, &mut ram, "3ds", 0x01, &sha256(&shard_a)).unwrap().unwrap();
    assert_eq!(ram_hit.platform(), "3ds");
    assert_eq!(fs.read_count(), 0);

    // Fresh RAM cache hits SD and promotes bucket 0x01.
    let mut fresh_ram = ShardCache::new();
    let sd_hit = cache.load_shard(&fs, &mut fresh_ram, "3ds", 0x01, &sha256(&shard_a)).unwrap().unwrap();
    assert_eq!(sd_hit.platform(), "3ds");

    // Inserting shard C evicts LRU 0x02, keeping 0x01.
    cache.put_shard(&fs, &mut fresh_ram, "nds", 0x03, &shard_c).unwrap();
    assert!(fs.exists(&cache.shard_path("3ds", "01").unwrap()));
    assert!(!fs.exists(&cache.shard_path("3ds", "02").unwrap()));
    assert!(fs.exists(&cache.shard_path("nds", "03").unwrap()));
    assert!(cache.tracked_shard_bytes(&fs).unwrap() <= budget);

    // Mismatched SHA-256 on SD is deleted cleanly.
    let path_c = cache.shard_path("nds", "03").unwrap();
    let mut bad_hash = sha256(&shard_c);
    bad_hash[0] ^= 0xFF;
    let mut empty_ram = ShardCache::new();
    assert!(cache.load_shard(&fs, &mut empty_ram, "nds", 0x03, &bad_hash).unwrap().is_none());
    assert!(!fs.exists(&path_c));

    // Corrupt zlib bytes on SD are also deleted cleanly.
    fs.seed_file(&path_c, b"not-valid-zlib");
    assert!(cache.load_shard(&fs, &mut empty_ram, "nds", 0x03, &sha256(b"not-valid-zlib")).unwrap().is_none());
    assert!(!fs.exists(&path_c));

    // Oversized cached shard on SD is purged cleanly without panicking.
    fs.seed_oversized(&path_c, (MAX_SHARD_COMPRESSED_BYTES as u64) + 4096);
    assert!(cache.load_shard(&fs, &mut empty_ram, "nds", 0x03, &sha256(&shard_c)).unwrap().is_none());
    assert!(!fs.exists(&path_c));

    // Deleting lru.tsv rebuilds tracking from existing `.z` files on SD.
    remove_if_exists(&fs, &cache.shard_lru_path()).unwrap();
    assert_eq!(cache.tracked_shard_bytes(&fs).unwrap(), shard_a.len());

    // Rejects shard larger than SHARD_CACHE_BUDGET before writing anything.
    let too_big = vec![0u8; SHARD_CACHE_BUDGET + 1];
    let err = cache.put_shard(&fs, &mut empty_ram, "3ds", 0x04, &too_big).unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::FileTooLarge);
    assert!(!fs.exists(&cache.shard_path("3ds", "04").unwrap()));
}

#[test]
fn shard_cache_enforces_full_2_mib_budget_by_unlinking_oldest_sd_files() {
    let fs = MockFs::new();
    let cache = StoreCacheFs::new("/3ds/kgb/store").unwrap();
    let mut ram = ShardCache::new();

    // Each shard is ~14 KiB; loop exceeds 2 MiB.
    let mut inserted = 0usize;
    let mut total_inserted = 0usize;
    for bucket in 0u8..=255 {
        let bytes = make_shard_bytes("3ds", bucket, 23_000);
        assert!(bytes.len() <= MAX_SHARD_COMPRESSED_BYTES, "bucket {bucket} len {}", bytes.len());
        total_inserted += bytes.len();
        cache.put_shard(&fs, &mut ram, "3ds", bucket, &bytes).unwrap();
        inserted += 1;
        assert!(cache.tracked_shard_bytes(&fs).unwrap() <= SHARD_CACHE_BUDGET);
        if total_inserted > SHARD_CACHE_BUDGET + 64_000 {
            break;
        }
    }
    assert!(total_inserted > SHARD_CACHE_BUDGET);
    assert!(inserted > 120);
    // Oldest bucket 0x00 was unlinked; newest stays cached.
    assert!(!fs.exists(&cache.shard_path("3ds", "00").unwrap()));
    let newest = format!("{:02x}", inserted - 1);
    assert!(fs.exists(&cache.shard_path("3ds", &newest).unwrap()));
}
