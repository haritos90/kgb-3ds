//! Tests for 256-shard descriptions, manifests and LRU cache.

use miniz_oxide::deflate::compress_to_vec_zlib;
use sha2::{Digest, Sha256};

use super::super::ExtrasError;
use super::super::shard::{
    MAX_KEPT, MAX_MANIFEST_BYTES, MAX_SHARD_COMPRESSED_BYTES, MAX_SHARD_RAW_BYTES, MAX_TEXT_BYTES, SHARD_COUNT, Shard,
    ShardCache, ShardEntry, ShardManifest, ShardText, ShotFolder, ShotPointer, shard_bucket, shard_filename, shard_key,
    shard_lookup_key,
};
use crate::bytes::hex;

const SAMPLE_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn pack_zlib(raw: &str) -> Vec<u8> {
    compress_to_vec_zlib(raw.as_bytes(), 9)
}

fn sha256_lower(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes)).to_ascii_lowercase()
}

fn sample_manifest_with(bucket: u8, raw_bytes: usize, packed: &[u8], keys: usize, texts: usize) -> Vec<u8> {
    let empty_raw = "kgb-desc\t1\t3ds\n";
    let empty_packed = pack_zlib(empty_raw);
    let empty_sha = sha256_lower(&empty_packed);
    let target_sha = sha256_lower(packed);
    let mut lines = vec!["shard\traw_bytes\tz_bytes\tkeys\ttexts\tsha256".to_string()];
    for idx in 0..SHARD_COUNT {
        if idx == usize::from(bucket) {
            lines.push(format!("{idx:02x}\t{raw_bytes}\t{}\t{keys}\t{texts}\t{target_sha}", packed.len()));
        } else {
            lines.push(format!("{idx:02x}\t{}\t{}\t0\t0\t{empty_sha}", empty_raw.len(), empty_packed.len()));
        }
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text.into_bytes()
}

#[test]
fn deterministic_shard_keys_and_crc32_buckets_match_schema() {
    assert_eq!(shard_key("3ds", "0004000000010200", Some("CTR-P-ABCE")), "ABC");
    assert_eq!(shard_key("3ds", "0004000000010200", Some("CTR-P-a1bE")), "A1B");
    assert_eq!(shard_key("3ds", "0004000000010200", Some("CTR-H-ABCE")), "0004000000010200");
    assert_eq!(shard_key("3ds", "0004000000010200", Some("CTR-P-AB_E")), "0004000000010200");
    assert_eq!(shard_key("3ds", "0004000000010200", Some("CTR-P-ABC")), "0004000000010200");
    assert_eq!(shard_key("3ds", "0004000000010200", Some("CTR-P-ABCD-1")), "0004000000010200");
    assert_eq!(shard_key("3ds", "0004000000010200", None), "0004000000010200");

    assert_eq!(shard_key("nds", "amce", None), "AMC");
    assert_eq!(shard_key("dsi", " K9PE ", None), "K9P");
    assert_eq!(shard_key("nds", "AB_E", None), "AB_E");
    assert_eq!(shard_key("dsi", "XYZ", None), "XYZ");

    assert_eq!(shard_key("gba", "88dab27f", None), "88dab27f");
    assert_eq!(shard_key("psx", "SLUS-00067", None), "SLUS-00067");

    assert_eq!(shard_lookup_key("3ds", "00040000000fc500"), "00040000000FC500");
    assert_eq!(shard_lookup_key("nds", "amce"), "AMCE");
    assert_eq!(shard_lookup_key("dsi", " k9pe "), "K9PE");
    assert_eq!(shard_lookup_key("gba", "88dab27f"), "88dab27f");

    assert_eq!(shard_bucket("BTR"), 0x34);
    assert_eq!(shard_bucket("ABC"), 0x48);
    assert_eq!(shard_bucket("AMC"), 0x87);
    assert_eq!(shard_bucket("0004000000010200"), 0x2C);
    assert_eq!(shard_bucket("123456789"), 0x26);
    assert_eq!(shard_filename(0x05), "05.z");
    assert_eq!(shard_filename(0x34), "34.z");
    assert_eq!(shard_filename(0x48), "48.z");
}

#[test]
fn valid_shard_lookup_unescapes_text_and_builds_urls() {
    let payload = concat!(
        "kgb-desc\t1\t3ds\n",
        "I\t0004000000010000\t0\tbase\t2\t\n",
        "I\t0004000000020000\t0\t\t\t\n",
        "I\t0004000000030000\t\tdigital-demos\t1\t\n",
        "T\t0\t3dsdb\ten\tCobalt Drift\\nTab\\there and slash \\\\n literal.\n",
    );
    let shard = Shard::from_zlib(&pack_zlib(payload)).unwrap();
    assert_eq!(shard.platform(), "3ds");
    assert_eq!(shard.key_count(), 3);
    assert_eq!(shard.text_count(), 1);
    assert_eq!(shard.raw_bytes(), payload.len());

    let first = shard.lookup("0004000000010000").unwrap();
    assert_eq!(
        first,
        ShardEntry {
            key: "0004000000010000".into(),
            description: Some(ShardText {
                source: "3dsdb".into(),
                lang: "en".into(),
                text: "Cobalt Drift\nTab\there and slash \\n literal.".into(),
            }),
            shots: Some(ShotPointer { folder: ShotFolder::Base, count: 2, target_id: "0004000000010000".into() }),
        }
    );
    let urls = first.shots.as_ref().unwrap().urls(SAMPLE_COMMIT).unwrap();
    assert_eq!(
        urls,
        vec![
            format!(
                "https://raw.githubusercontent.com/ghost-land/3dsdb/{SAMPLE_COMMIT}/db/3ds/base/0004000000010000/screenshots/screenshot_1.jpg"
            ),
            format!(
                "https://raw.githubusercontent.com/ghost-land/3dsdb/{SAMPLE_COMMIT}/db/3ds/base/0004000000010000/screenshots/screenshot_2.jpg"
            ),
        ]
    );

    let second = shard.lookup("0004000000020000").unwrap();
    assert!(second.description.is_some());
    assert!(second.shots.is_none());

    let third = shard.lookup("0004000000030000").unwrap();
    assert!(third.description.is_none());
    assert_eq!(third.shots.as_ref().unwrap().folder, ShotFolder::DigitalDemos);

    assert_eq!(shard.lookup("0004000000005000"), None);
    assert_eq!(shard.lookup("0004000000015000"), None);
    assert_eq!(shard.lookup("0004000000099999"), None);
}

#[test]
fn dsi_shard_uses_shot_id_override_and_empty_shard_parses() {
    let payload = concat!(
        "kgb-desc\t1\tdsi\n",
        "I\tK4GE\t0\tdsiware\t3\t000480044B344745\n",
        "T\t0\tgametdb\t\tPebble Quest synopsis.\n",
    );
    let shard = Shard::from_zlib(&pack_zlib(payload)).unwrap();
    let entry = shard.lookup("K4GE").unwrap();
    let shots = entry.shots.unwrap();
    assert_eq!(shots.target_id, "000480044B344745");
    assert_eq!(
        shots.url(SAMPLE_COMMIT, 3).unwrap(),
        format!(
            "https://raw.githubusercontent.com/ghost-land/3dsdb/{SAMPLE_COMMIT}/db/3ds/dsiware/000480044B344745/screenshots/screenshot_3.jpg"
        )
    );
    assert_eq!(entry.description.unwrap().lang, "");

    let empty = Shard::from_zlib(&pack_zlib("kgb-desc\t1\tnds\n")).unwrap();
    assert_eq!(empty.platform(), "nds");
    assert_eq!(empty.key_count(), 0);
    assert_eq!(empty.text_count(), 0);
    assert_eq!(empty.lookup("AMCE"), None);
}

#[test]
fn shard_rejects_oversized_corrupt_and_bomb_payloads() {
    let oversized_packed = vec![0x78; MAX_SHARD_COMPRESSED_BYTES + 1];
    assert_eq!(Shard::from_zlib(&oversized_packed), Err(ExtrasError::TooLarge));

    let bomb_raw = vec![b'A'; MAX_SHARD_RAW_BYTES + 1024];
    let bomb_packed = compress_to_vec_zlib(&bomb_raw, 9);
    assert!(bomb_packed.len() <= MAX_SHARD_COMPRESSED_BYTES);
    assert_eq!(Shard::from_zlib(&bomb_packed), Err(ExtrasError::TooLarge));

    assert_eq!(Shard::from_zlib(b""), Err(ExtrasError::CorruptCompression));
    assert_eq!(Shard::from_zlib(b"not zlib data"), Err(ExtrasError::CorruptCompression));

    let bad_utf8 = compress_to_vec_zlib(&[0xFF, 0xFE, 0xFD], 6);
    assert_eq!(Shard::from_zlib(&bad_utf8), Err(ExtrasError::InvalidUtf8));
}

#[test]
fn shard_rejects_malformed_rows_bad_order_and_url_injection() {
    let cases = [
        ("kgb-desc\t2\t3ds\n", ExtrasError::BadHeader),
        ("wrong\t1\t3ds\n", ExtrasError::BadHeader),
        (
            "kgb-desc\t1\t3ds\nI\t0004000000020000\t0\t\t\t\nI\t0004000000010000\t0\t\t\t\nT\t0\t3dsdb\ten\tA\n",
            ExtrasError::UnsortedKeys,
        ),
        (
            "kgb-desc\t1\t3ds\nI\t0004000000010000\t0\t\t\t\nI\t0004000000010000\t0\t\t\t\nT\t0\t3dsdb\ten\tA\n",
            ExtrasError::DuplicateKey,
        ),
        ("kgb-desc\t1\t3ds\nT\t0\t3dsdb\ten\tA\nI\t0004000000010000\t0\t\t\t\n", ExtrasError::MalformedRow),
        ("kgb-desc\t1\t3ds\nI\t0004000000010000\t1\t\t\t\nT\t0\t3dsdb\ten\tA\n", ExtrasError::OutOfBounds),
        ("kgb-desc\t1\t3ds\nI\t0004000000010000\t0\t../evil\t1\t\nT\t0\t3dsdb\ten\tA\n", ExtrasError::InvalidFolder),
        ("kgb-desc\t1\t3ds\nI\t0004000000010000\t0\tbase\t8\t\nT\t0\t3dsdb\ten\tA\n", ExtrasError::OutOfBounds),
        ("kgb-desc\t1\t3ds\nI\t0004000000010000\t0\tbase\t0\t\nT\t0\t3dsdb\ten\tA\n", ExtrasError::OutOfBounds),
        (
            "kgb-desc\t1\t3ds\nI\t0004000000010000\t0\tbase\t1\t../../bad\nT\t0\t3dsdb\ten\tA\n",
            ExtrasError::MalformedRow,
        ),
        ("kgb-desc\t1\t3ds\nI\t0004000000010000\t0\t\t\t\nT\t0\t3dsdb\ten\tbad\\xescape\n", ExtrasError::InvalidText),
        ("kgb-desc\t1\t3ds\nI\t0004000000010000\t0\t\t\t\nT\t1\t3dsdb\ten\tgap\n", ExtrasError::OutOfBounds),
    ];
    for (raw, want) in cases {
        assert_eq!(Shard::from_zlib(&pack_zlib(raw)), Err(want), "{raw:?}");
    }

    let too_long = format!(
        "kgb-desc\t1\t3ds\nI\t0004000000010000\t0\t\t\t\nT\t0\t3dsdb\ten\t{}\n",
        "x".repeat(MAX_TEXT_BYTES + 1)
    );
    assert_eq!(Shard::from_zlib(&pack_zlib(&too_long)), Err(ExtrasError::TooLarge));

    let ptr = ShotPointer { folder: ShotFolder::Base, count: 2, target_id: "0004000000010000".into() };
    assert_eq!(ptr.url("short", 1), Err(ExtrasError::InvalidCommit));
    assert_eq!(ptr.url(&"g".repeat(40), 1), Err(ExtrasError::InvalidCommit));
    assert_eq!(ptr.url(SAMPLE_COMMIT, 0), Err(ExtrasError::OutOfBounds));
    assert_eq!(ptr.url(SAMPLE_COMMIT, 3), Err(ExtrasError::OutOfBounds));
    let bad_ptr = ShotPointer { folder: ShotFolder::Base, count: 1, target_id: "../etc/passwd".into() };
    assert_eq!(bad_ptr.url(SAMPLE_COMMIT, 1), Err(ExtrasError::MalformedRow));
}

#[test]
fn shard_manifest_verifies_sha256_sizes_and_counts() {
    let raw = "kgb-desc\t1\t3ds\nI\t0004000000010000\t0\tbase\t1\t\nT\t0\t3dsdb\ten\tLantern Echo.\n";
    let packed = pack_zlib(raw);
    let manifest_bytes = sample_manifest_with(0x0A, raw.len(), &packed, 1, 1);
    let manifest_hash: [u8; 32] = Sha256::digest(&manifest_bytes).into();

    let manifest = ShardManifest::parse_verified(&manifest_bytes, &manifest_hash).unwrap();
    let shard = manifest.open_shard(0x0A, "3ds", &packed).unwrap();
    assert_eq!(shard.lookup("0004000000010000").unwrap().description.unwrap().text, "Lantern Echo.");

    let mut wrong_hash = manifest_hash;
    wrong_hash[0] ^= 0xFF;
    assert_eq!(ShardManifest::parse_verified(&manifest_bytes, &wrong_hash), Err(ExtrasError::HashMismatch));

    let mut tampered = packed.clone();
    tampered[0] ^= 0x01;
    assert_eq!(manifest.verify_shard(0x0A, &tampered), Err(ExtrasError::HashMismatch));
    assert_eq!(manifest.open_shard(0x0A, "nds", &packed), Err(ExtrasError::PlatformMismatch));
}

#[test]
fn shard_cache_evicts_least_recently_used_and_clears() {
    let mut cache = ShardCache::new();
    assert!(cache.is_empty());
    let make = |idx: u8| {
        let raw = format!("kgb-desc\t1\t3ds\nI\t00040000000000{idx:02X}\t0\t\t\t\nT\t0\t3dsdb\ten\tItem {idx}\n");
        Shard::from_zlib(&pack_zlib(&raw)).unwrap()
    };

    for idx in 0..4u8 {
        cache.insert(idx, make(idx));
    }
    assert_eq!(cache.len(), MAX_KEPT);
    assert!(cache.ram_bytes() <= MAX_KEPT * MAX_SHARD_RAW_BYTES);

    // Touch bucket 0 so bucket 1 becomes least recently used.
    assert!(cache.lookup("3ds", 0).is_some());
    cache.insert(4, make(4));
    assert_eq!(cache.len(), MAX_KEPT);
    assert!(cache.lookup("3ds", 1).is_none());
    assert!(cache.lookup("3ds", 0).is_some());
    assert!(cache.lookup("3ds", 4).is_some());

    // Cache derives platform from the shard itself.
    let nds = Shard::from_zlib(&pack_zlib("kgb-desc\t1\tnds\n")).unwrap();
    cache.insert(0, nds);
    assert_eq!(cache.lookup("nds", 0).unwrap().platform(), "nds");
    assert_eq!(cache.lookup("3ds", 0).unwrap().platform(), "3ds");

    cache.clear();
    assert!(cache.is_empty());
    assert_eq!(cache.ram_bytes(), 0);
}

#[test]
fn shard_rejects_trailing_zlib_bytes_hidden_controls_and_oversized_manifest() {
    let raw = "kgb-desc\t1\t3ds\nI\t0004000000010000\t0\t\t\t\nT\t0\t3dsdb\ten\tClean text.\n";
    let mut with_trailing = pack_zlib(raw);
    with_trailing.extend_from_slice(b"TRAILING");
    assert_eq!(Shard::from_zlib(&with_trailing), Err(ExtrasError::CorruptCompression));

    for bad in ["\u{009B}31m", "\u{202E}abc", "\u{2066}iso", "a\u{2028}b", "a\u{2029}b", "\u{200B}z"] {
        let payload = format!("kgb-desc\t1\t3ds\nI\t0004000000010000\t0\t\t\t\nT\t0\t3dsdb\ten\t{bad}\n");
        assert_eq!(Shard::from_zlib(&pack_zlib(&payload)), Err(ExtrasError::InvalidText), "{bad:?}");
    }

    let oversized_manifest = vec![b'x'; MAX_MANIFEST_BYTES + 1];
    assert_eq!(ShardManifest::parse_verified(&oversized_manifest, &[0u8; 32]), Err(ExtrasError::TooLarge));
}

#[test]
fn shard_cache_verifies_sha256_promotes_lru_and_evicts_mismatches() {
    let mut cache = ShardCache::new();
    let make = |idx: u8| {
        let raw = format!("kgb-desc\t1\t3ds\nI\t00040000000000{idx:02X}\t0\t\t\t\nT\t0\t3dsdb\ten\tItem {idx}\n");
        let packed = pack_zlib(&raw);
        let digest: [u8; 32] = Sha256::digest(&packed).into();
        (digest, Shard::from_zlib(&packed).unwrap())
    };

    let (d0, s0) = make(0);
    let (d1, s1) = make(1);
    let (d2, s2) = make(2);
    let (d3, s3) = make(3);
    let (d4, s4) = make(4);

    // Unverified insert never satisfies lookup_verified and is evicted.
    cache.insert(0, s0.clone());
    assert!(cache.lookup_verified("3ds", 0, &d0).is_none());
    assert!(cache.is_empty());

    cache.insert_verified(0, d0, s0);
    cache.insert_verified(1, d1, s1);
    cache.insert_verified(2, d2, s2);
    cache.insert_verified(3, d3, s3);

    // Touching bucket 0 promotes it ahead of bucket 1.
    assert!(cache.lookup_verified("3ds", 0, &d0).is_some());
    cache.insert_verified(4, d4, s4);
    assert!(cache.lookup_verified("3ds", 1, &d1).is_none());
    assert!(cache.lookup_verified("3ds", 0, &d0).is_some());

    // Wrong digest evicts the stale RAM entry immediately.
    let mut wrong = d0;
    wrong[0] ^= 0xFF;
    assert!(cache.lookup_verified("3ds", 0, &wrong).is_none());
    assert!(cache.lookup("3ds", 0).is_none());
    assert!(cache.remove("3ds", 4));
    assert!(!cache.remove("3ds", 4));
}
