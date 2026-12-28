//! Regression tests for RAM shard digests and SD LRU invariants.

use std::fmt::Write;

use miniz_oxide::deflate::compress_to_vec_zlib;
use sha2::{Digest, Sha256};

use super::super::super::extras::shard::ShardCache;
use super::super::cache_fs::StoreCacheFs;
use super::mock::MockFs;

fn shard_with_text(platform: &str, key: &str, text: &str) -> Vec<u8> {
    let raw = format!("kgb-desc\t1\t{platform}\nI\t{key}\t0\t\t\t\nT\t0\t3dsdb\ten\t{text}\n");
    compress_to_vec_zlib(raw.as_bytes(), 6)
}

fn padded_shard(platform: &str, bucket: u8, pad_bytes: usize) -> Vec<u8> {
    let mut raw = format!("kgb-desc\t1\t{platform}\nI\t000400000000{bucket:04X}\t0\t\t\t\nT\t0\t3dsdb\ten\t");
    let mut state = (u64::from(bucket) + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (pad_bytes as u64);
    for _ in 0..pad_bytes {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        let ch = (b'a' + ((state >> 33) as u8 % 26)) as char;
        raw.push(ch);
    }
    raw.push('\n');
    compress_to_vec_zlib(raw.as_bytes(), 1)
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn disk_shard_bytes(fs: &MockFs) -> usize {
    fs.all_files()
        .into_iter()
        .filter(|path| crate::paths::has_extension(path, &["z"]))
        .map(|path| fs.stat_size(&path))
        .sum()
}

#[test]
fn ram_shard_hit_rejects_mismatched_expected_sha256_on_same_cache() {
    let fs = MockFs::new();
    let cache = StoreCacheFs::new("/3ds/kgb/store").unwrap();
    let mut ram = ShardCache::new();

    let v1 = shard_with_text("3ds", "0004000000010000", "Version ONE.");
    let v2 = shard_with_text("3ds", "0004000000010000", "Version TWO.");
    cache.put_shard(&fs, &mut ram, "3ds", 0x48, &v1).unwrap();

    // Matching hash hits RAM with zero SD reads.
    fs.reset_counts();
    let hit = cache.load_shard(&fs, &mut ram, "3ds", 0x48, &sha256(&v1)).unwrap().unwrap();
    assert_eq!(hit.lookup("0004000000010000").unwrap().description.unwrap().text, "Version ONE.");
    assert_eq!(fs.read_count(), 0);

    // Mismatched hash rejects stale RAM shard and purges SD.
    let miss = cache.load_shard(&fs, &mut ram, "3ds", 0x48, &sha256(&v2)).unwrap();
    assert!(miss.is_none(), "RAM shard hit bypassed expected_sha256");
    assert!(!fs.exists(&cache.shard_path("3ds", "48").unwrap()));

    // Storing v2 updates RAM and serves v2 on matching hash.
    cache.put_shard(&fs, &mut ram, "3ds", 0x48, &v2).unwrap();
    let fresh = cache.load_shard(&fs, &mut ram, "3ds", 0x48, &sha256(&v2)).unwrap().unwrap();
    assert_eq!(fresh.lookup("0004000000010000").unwrap().description.unwrap().text, "Version TWO.");
}

#[test]
fn lru_enforces_budget_across_touch_corrupt_index_and_write_failures() {
    // Case A: touch_lru evicts when SD budget overflows.
    let fs_a = MockFs::new();
    let s1 = padded_shard("3ds", 0x01, 300);
    let s2 = padded_shard("3ds", 0x02, 300);
    let s3 = padded_shard("3ds", 0x03, 300);
    let budget = s1.len() + s2.len() + 8;
    let cache = StoreCacheFs::with_shard_budget("/3ds/kgb/store", budget).unwrap();
    let mut ram = ShardCache::new();
    cache.put_shard(&fs_a, &mut ram, "3ds", 0x01, &s1).unwrap();
    cache.put_shard(&fs_a, &mut ram, "3ds", 0x02, &s2).unwrap();
    // Seed an untracked shard and load with fresh RAM.
    fs_a.seed_file(&cache.shard_path("3ds", "03").unwrap(), &s3);
    let mut fresh_ram = ShardCache::new();
    assert!(cache.load_shard(&fs_a, &mut fresh_ram, "3ds", 0x03, &sha256(&s3)).unwrap().is_some());
    assert!(cache.tracked_shard_bytes(&fs_a).unwrap() <= budget);
    assert!(disk_shard_bytes(&fs_a) <= budget);

    // Case B: corrupt lru.tsv reconciles existing `.z` files.
    let fs_b = MockFs::new();
    let mut ram_b = ShardCache::new();
    cache.put_shard(&fs_b, &mut ram_b, "3ds", 0x01, &s1).unwrap();
    cache.put_shard(&fs_b, &mut ram_b, "3ds", 0x02, &s2).unwrap();
    fs_b.seed_file(&cache.shard_lru_path(), b"corrupt\tline\n");
    cache.put_shard(&fs_b, &mut ram_b, "3ds", 0x03, &s3).unwrap();
    assert!(disk_shard_bytes(&fs_b) <= budget, "corrupt lru.tsv orphaned live shards");
    assert_eq!(cache.tracked_shard_bytes(&fs_b).unwrap(), disk_shard_bytes(&fs_b));

    // Empty lru.tsv also reconciles against live `.z` files.
    fs_b.seed_file(&cache.shard_lru_path(), b"");
    assert_eq!(cache.tracked_shard_bytes(&fs_b).unwrap(), disk_shard_bytes(&fs_b));

    // Case C: failed save_lru cleans up newly written `.z` file.
    let fs_c = MockFs::new();
    let mut ram_c = ShardCache::new();
    cache.put_shard(&fs_c, &mut ram_c, "3ds", 0x01, &s1).unwrap();
    fs_c.fail_writes_ending(Some("lru.tsv.kgb-part"), false);
    assert!(cache.put_shard(&fs_c, &mut ram_c, "3ds", 0x02, &s2).is_err());
    fs_c.fail_writes_ending(None, false);
    assert!(!fs_c.exists(&cache.shard_path("3ds", "02").unwrap()), "failed save_lru left orphan .z");
    assert_eq!(cache.tracked_shard_bytes(&fs_c).unwrap(), disk_shard_bytes(&fs_c));

    // Case D: failed replacement keeps existing `.z` tracked in lru.tsv.
    let fs_d = MockFs::new();
    let mut ram_d = ShardCache::new();
    let big_budget = s1.len() + s2.len() + 32;
    let cache_d = StoreCacheFs::with_shard_budget("/3ds/kgb/store", big_budget).unwrap();
    cache_d.put_shard(&fs_d, &mut ram_d, "3ds", 0x01, &s1).unwrap();
    cache_d.put_shard(&fs_d, &mut ram_d, "3ds", 0x02, &s2).unwrap();
    let bigger_s1 = padded_shard("3ds", 0x01, 500);
    assert!(bigger_s1.len() <= big_budget);
    fs_d.fail_writes_ending(Some("01.z.kgb-part"), false);
    assert!(cache_d.put_shard(&fs_d, &mut ram_d, "3ds", 0x01, &bigger_s1).is_err());
    fs_d.fail_writes_ending(None, false);
    assert!(fs_d.exists(&cache_d.shard_path("3ds", "01").unwrap()));
    assert_eq!(cache_d.tracked_shard_bytes(&fs_d).unwrap(), disk_shard_bytes(&fs_d));

    // Corrupt lru.tsv with bad rows still reconciles cleanly.
    let mut junk = String::new();
    for idx in 0..10 {
        writeln!(junk, "bad\trow\t{idx}").unwrap();
    }
    fs_d.seed_file(&cache_d.shard_lru_path(), junk.as_bytes());
    assert_eq!(cache_d.tracked_shard_bytes(&fs_d).unwrap(), disk_shard_bytes(&fs_d));
}

#[test]
fn cloned_cache_never_cross_matches_stale_ram_and_preserves_lru_hits() {
    let fs = MockFs::new();
    let cache_a = StoreCacheFs::new("/3ds/kgb/store").unwrap();
    let cache_b = cache_a.clone();
    let mut ram_a = ShardCache::new();
    let mut ram_b = ShardCache::new();

    // Equal raw_bytes, keys, and texts across two distinct digests.
    let v1 = shard_with_text("3ds", "0004000000010000", "Version ONE!");
    let v2 = shard_with_text("3ds", "0004000000010000", "Version TWO!");
    cache_a.put_shard(&fs, &mut ram_a, "3ds", 0x48, &v1).unwrap();
    cache_b.put_shard(&fs, &mut ram_b, "3ds", 0x48, &v2).unwrap();

    // Cloned cache_a with stale ram_a must reload v2 from SD.
    let loaded = cache_a.load_shard(&fs, &mut ram_a, "3ds", 0x48, &sha256(&v2)).unwrap().unwrap();
    assert_eq!(loaded.lookup("0004000000010000").unwrap().description.unwrap().text, "Version TWO!");

    // Single-cache LRU promotion survives 5th insert with zero SD reads.
    let mut ram_lru = ShardCache::new();
    let mut digests = Vec::new();
    for idx in 1..=5u8 {
        let bytes = shard_with_text("3ds", &format!("00040000000000{idx:02X}"), &format!("Shard {idx}"));
        digests.push(sha256(&bytes));
        if idx <= 4 {
            cache_a.put_shard(&fs, &mut ram_lru, "3ds", idx, &bytes).unwrap();
        }
    }
    // Promote bucket 1 to MRU; 5th insert evicts bucket 2.
    assert!(cache_a.load_shard(&fs, &mut ram_lru, "3ds", 1, &digests[0]).unwrap().is_some());
    let fifth = shard_with_text("3ds", "0004000000000005", "Shard 5");
    cache_a.put_shard(&fs, &mut ram_lru, "3ds", 5, &fifth).unwrap();
    fs.reset_counts();
    let mru_hit = cache_a.load_shard(&fs, &mut ram_lru, "3ds", 1, &digests[0]).unwrap().unwrap();
    assert_eq!(mru_hit.lookup("0004000000000001").unwrap().description.unwrap().text, "Shard 1");
    assert_eq!(fs.read_count(), 0, "MRU shard forced unnecessary SD read");
}

#[test]
fn lru_cleans_tiny_corrupt_shards_and_removes_aside_on_invalidation() {
    // Tiny/zero-byte `.z` files are removed once without rescan loops.
    let fs_a = MockFs::new();
    let cache = StoreCacheFs::new("/3ds/kgb/store").unwrap();
    let good = padded_shard("3ds", 0x01, 200);
    let mut ram = ShardCache::new();
    cache.put_shard(&fs_a, &mut ram, "3ds", 0x01, &good).unwrap();
    fs_a.seed_file(&cache.shard_path("3ds", "02").unwrap(), b"");
    fs_a.seed_file(&cache.shard_path("3ds", "03").unwrap(), b"12345");
    fs_a.seed_file(&cache.shard_lru_path(), b"corrupt\n");

    assert_eq!(cache.tracked_shard_bytes(&fs_a).unwrap(), good.len());
    assert!(!fs_a.exists(&cache.shard_path("3ds", "02").unwrap()));
    assert!(!fs_a.exists(&cache.shard_path("3ds", "03").unwrap()));
    // Second read must succeed without rewriting lru.tsv.
    fs_a.fail_writes_ending(Some("lru.tsv.kgb-part"), false);
    assert_eq!(cache.tracked_shard_bytes(&fs_a).unwrap(), good.len());
    fs_a.fail_writes_ending(None, false);

    // Failed save_lru removes both lru.tsv and its `.kgb-old` aside.
    let fs_b = MockFs::new();
    let mut ram_b = ShardCache::new();
    let s1 = padded_shard("3ds", 0x01, 200);
    let s1_big = padded_shard("3ds", 0x01, 350);
    cache.put_shard(&fs_b, &mut ram_b, "3ds", 0x01, &s1).unwrap();
    let aside = crate::card::aside_path(&cache.shard_lru_path());
    fs_b.seed_file(&aside, b"3ds\t01\t999\n");
    fs_b.fail_writes_ending(Some("lru.tsv.kgb-part"), false);
    assert!(cache.put_shard(&fs_b, &mut ram_b, "3ds", 0x01, &s1_big).is_err());
    fs_b.fail_writes_ending(None, false);
    assert!(!fs_b.exists(&aside), "stale lru aside file survived invalidation");
    assert_eq!(cache.tracked_shard_bytes(&fs_b).unwrap(), s1_big.len());
}
