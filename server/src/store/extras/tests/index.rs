//! Tests for master manifests, bounded gzip and shot pointer tables.

use ed25519_compact::{KeyPair, Seed};
use miniz_oxide::deflate::compress_to_vec;
use sha2::{Digest, Sha256};

use super::super::ExtrasError;
use super::super::index::{
    MAX_GZIP_MEMBERS, MAX_INDEX_BYTES, MAX_SHOTS_PACKED_BYTES, MAX_SHOTS_RAW_BYTES, RetroIndex, ShotsTable, StoreIndex,
    decompress_gzip_bounded,
};
use super::super::shard::{ShotFolder, ShotPointer};
use crate::bytes::hex;
use crate::signature::Key;

const SAMPLE_COMMIT: &str = "657f94d9c57ffab3fd653d11ac0364120f9ddb35";

pub(super) fn pack_gzip(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 2, 0xFF];
    out.extend(compress_to_vec(raw, 9));
    out.extend(crc32fast::hash(raw).to_le_bytes());
    out.extend((raw.len() as u32).to_le_bytes());
    out
}

fn sha256_lower(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes)).to_ascii_lowercase()
}

fn test_keypair() -> (KeyPair, Key) {
    let pair = KeyPair::from_seed(Seed::new([0x37; Seed::BYTES]));
    let key = Key(*pair.pk);
    (pair, key)
}

#[test]
fn bounded_gzip_handles_flags_multimember_and_rejects_bombs_and_corruption() {
    let plain = b"Cobalt Drift\t1\nPebble Quest\t2\n";
    let simple = pack_gzip(plain);
    assert_eq!(decompress_gzip_bounded(&simple, 1024, 1024).unwrap(), plain);

    // Header with FEXTRA + FNAME + FCOMMENT + FHCRC.
    let mut flagged = vec![0x1F, 0x8B, 8, 0x1E, 0, 0, 0, 0, 0, 3];
    flagged.extend(2u16.to_le_bytes());
    flagged.extend(b"EX");
    flagged.extend(b"sample.tsv\0");
    flagged.extend(b"comment\0");
    let hcrc = (crc32fast::hash(&flagged) & 0xFFFF) as u16;
    flagged.extend(hcrc.to_le_bytes());
    flagged.extend(compress_to_vec(plain, 6));
    flagged.extend(crc32fast::hash(plain).to_le_bytes());
    flagged.extend((plain.len() as u32).to_le_bytes());
    assert_eq!(decompress_gzip_bounded(&flagged, 1024, 1024).unwrap(), plain);

    // Concatenated two-member gzip stream.
    let mut two = pack_gzip(b"part one\n");
    two.extend(pack_gzip(b"part two\n"));
    assert_eq!(decompress_gzip_bounded(&two, 1024, 1024).unwrap(), b"part one\npart two\n");

    // Gzip bomb exceeds raw cap cleanly.
    let bomb_raw = vec![b'0'; 65_536];
    let bomb_gz = pack_gzip(&bomb_raw);
    assert!(bomb_gz.len() < 4096);
    assert_eq!(decompress_gzip_bounded(&bomb_gz, 4096, 8192), Err(ExtrasError::TooLarge));

    // Oversized packed input.
    assert_eq!(decompress_gzip_bounded(&simple, simple.len() - 1, 1024), Err(ExtrasError::TooLarge));

    // Corrupt CRC32, size, trailing bytes, magic or truncated streams.
    let mut bad_crc = simple.clone();
    let tail = bad_crc.len() - 8;
    bad_crc[tail] ^= 0xFF;
    assert_eq!(decompress_gzip_bounded(&bad_crc, 1024, 1024), Err(ExtrasError::CorruptCompression));

    let mut bad_size = simple.clone();
    let last = bad_size.len() - 1;
    bad_size[last] ^= 0x01;
    assert_eq!(decompress_gzip_bounded(&bad_size, 1024, 1024), Err(ExtrasError::CorruptCompression));

    let mut trailing = simple.clone();
    trailing.extend(b"junk");
    assert_eq!(decompress_gzip_bounded(&trailing, 1024, 1024), Err(ExtrasError::CorruptCompression));

    assert_eq!(decompress_gzip_bounded(b"", 1024, 1024), Err(ExtrasError::CorruptCompression));
    assert_eq!(decompress_gzip_bounded(&simple[..10], 1024, 1024), Err(ExtrasError::CorruptCompression));
}

#[test]
fn bounded_gzip_caps_capacity_at_max_raw_and_member_count() {
    let max_raw = 1_048_576;
    let mut stream = pack_gzip(&vec![b'A'; 2047]);
    stream.extend(pack_gzip(&vec![b'B'; max_raw - 2047]));
    let out = decompress_gzip_bounded(&stream, 4096, max_raw).unwrap();
    assert_eq!(out.len(), max_raw);
    assert!(out.capacity() <= max_raw, "capacity {} exceeded max_raw {max_raw}", out.capacity());

    let member = pack_gzip(b"x");
    let ok_multi = member.repeat(MAX_GZIP_MEMBERS);
    assert_eq!(decompress_gzip_bounded(&ok_multi, 4096, 1024).unwrap().len(), MAX_GZIP_MEMBERS);

    let empty_member = pack_gzip(b"");
    let too_many = empty_member.repeat(MAX_GZIP_MEMBERS + 1);
    assert_eq!(decompress_gzip_bounded(&too_many, 4096, 1024), Err(ExtrasError::LimitExceeded));
}

#[test]
fn store_index_parses_and_verifies_ed25519_signature() {
    let h1 = sha256_lower(b"manifest-3ds");
    let h2 = sha256_lower(b"shots-3ds-raw");
    let h2_gz = sha256_lower(b"shots-3ds-gz");
    let h3 = sha256_lower(b"collections-raw");
    let h3_gz = sha256_lower(b"collections-gz");
    let h4 = sha256_lower(b"ranks-gba-raw");
    let h4_gz = sha256_lower(b"ranks-gba-gz");
    let tpl = "https://raw.githubusercontent.com/ghost-land/3dsdb/{commit}/db/3ds/{folder}/{id}/screenshots/screenshot_{n}.jpg";
    let body = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t{tpl}\n\
         desc\t3ds\t{h1}\t3406157\t1488725\t7193\tshards=256;max_raw=23803;max_z=10284;with_desc=7193;with_shots=6299\n\
         shots\t3ds\t{h2}\t166442\t18376\t6299\tpacked_sha256={h2_gz};path=shots/3ds.shots.tsv.gz\n\
         collections\tall\t{h3}\t2048\t512\t4\tentries=40;packed_sha256={h3_gz};path=collections.tsv.gz\n\
         ranks\tgba\t{h4}\t40000\t12000\t800\tpacked_sha256={h4_gz};path=ranks/gba.ranks.tsv.gz\n"
    );

    let (pair, key) = test_keypair();
    let sig = pair.sk.sign(body.as_bytes(), None);
    let parsed = StoreIndex::parse_signed(body.as_bytes(), sig.as_ref(), &key).unwrap();
    assert_eq!(parsed.schema_version, 1);
    assert_eq!(parsed.signed_at, 1_700_000_000);
    assert_eq!(parsed.dsdb_commit, SAMPLE_COMMIT);

    let desc = parsed.desc("3ds").unwrap();
    assert_eq!(desc.count, 7193);
    assert_eq!(desc.shards, 256);
    assert_eq!(desc.max_raw, 23_803);
    assert_eq!(desc.max_z, 10_284);
    assert_eq!(desc.with_shots, 6299);

    let shots = parsed.shots("3ds").unwrap();
    assert_eq!(shots.path, "shots/3ds.shots.tsv.gz");
    assert!(shots.packed_sha256.is_some());

    let col = parsed.collections().unwrap();
    assert_eq!(col.collections, 4);
    assert_eq!(col.entries, 40);

    let ranks = parsed.ranks("gba").unwrap();
    assert_eq!(ranks.count, 800);
    assert_eq!(ranks.path, "ranks/gba.ranks.tsv.gz");

    // Tampered payload or signature is rejected.
    let mut bad_sig = *sig;
    bad_sig[0] ^= 0xFF;
    assert_eq!(StoreIndex::parse_signed(body.as_bytes(), &bad_sig, &key), Err(ExtrasError::BadSignature));
    let oversized = vec![b'x'; MAX_INDEX_BYTES + 1];
    assert_eq!(StoreIndex::parse(&oversized), Err(ExtrasError::TooLarge));
}

#[test]
fn store_index_rejects_bad_schema_commit_or_unsafe_paths() {
    let hash = sha256_lower(b"ok");
    let bad_path = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         shots\t3ds\t{hash}\t100\t50\t1\tpacked_sha256={hash};path=../evil.tsv.gz\n"
    );
    assert_eq!(StoreIndex::parse(bad_path.as_bytes()), Err(ExtrasError::MalformedRow));

    let bad_version = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t2\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n"
    );
    assert_eq!(StoreIndex::parse(bad_version.as_bytes()), Err(ExtrasError::BadHeader));

    let bad_commit = "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
        meta\tschema_version\t1\t0\t0\t0\t\n\
        meta\tsigned_at\t1700000000\t0\t0\t0\t\n\
        meta\t3dsdb_commit\tnot-a-commit\t0\t0\t0\t\n";
    assert_eq!(StoreIndex::parse(bad_commit.as_bytes()), Err(ExtrasError::InvalidCommit));
}

#[test]
fn retro_index_and_ranks_index_parse_verify_and_binary_search() {
    let h_gba = sha256_lower(b"gba-ranks-raw");
    let h_nds = sha256_lower(b"nds-ranks-raw");
    let body = format!(
        "table\trows\tsha256\tbytes\tpacked\n\
         gba.ranks\t912\t{h_gba}\t48210\t14320\n\
         nds.ranks\t1104\t{h_nds}\t61400\t19200\n"
    );
    let (pair, key) = test_keypair();
    let sig = pair.sk.sign(body.as_bytes(), None);
    let index = RetroIndex::parse_signed(body.as_bytes(), sig.as_ref(), &key).unwrap();
    assert_eq!(index.len(), 2);
    assert_eq!(index.ranks_for("gba").unwrap().rows, 912);
    assert_eq!(index.ranks_for("nds.ranks").unwrap().packed, 19_200);
    assert_eq!(index.entry("snes.ranks"), None);

    let unsorted = format!(
        "table\trows\tsha256\tbytes\tpacked\n\
         nds.ranks\t1\t{h_nds}\t10\t10\n\
         gba.ranks\t1\t{h_gba}\t10\t10\n"
    );
    assert_eq!(RetroIndex::parse(unsorted.as_bytes()), Err(ExtrasError::UnsortedKeys));

    let bad_name = format!("table\trows\tsha256\tbytes\tpacked\n../bad\t1\t{h_gba}\t10\t10\n");
    assert_eq!(RetroIndex::parse(bad_name.as_bytes()), Err(ExtrasError::MalformedRow));

    let trailing_dot = format!("table\trows\tsha256\tbytes\tpacked\ngba.\t1\t{h_gba}\t10\t10\n");
    assert_eq!(RetroIndex::parse(trailing_dot.as_bytes()), Err(ExtrasError::MalformedRow));
}

#[test]
fn store_index_rejects_duplicate_extra_bad_template_unsorted_and_zero_time() {
    let hash = sha256_lower(b"ok");
    let head = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n"
    );

    let dup_extra = format!("{head}shots\t3ds\t{hash}\t10\t5\t1\tpath=shots/a.gz;path=shots/b.gz\n");
    assert_eq!(StoreIndex::parse(dup_extra.as_bytes()), Err(ExtrasError::DuplicateKey));

    let bad_tpl = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\tjavascript:alert(1)\n"
    );
    assert_eq!(StoreIndex::parse(bad_tpl.as_bytes()), Err(ExtrasError::InvalidUrl));

    let zero_time = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t0\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n"
    );
    assert_eq!(StoreIndex::parse(zero_time.as_bytes()), Err(ExtrasError::OutOfBounds));

    let bad_meta_val = format!("{head}meta\textra_key\t\x07evil\t0\t0\t0\t\n");
    assert_eq!(StoreIndex::parse(bad_meta_val.as_bytes()), Err(ExtrasError::InvalidText));

    let dup_meta = format!("{head}meta\textra_key\ta\t0\t0\t0\t\nmeta\textra_key\tb\t0\t0\t0\t\n");
    assert_eq!(StoreIndex::parse(dup_meta.as_bytes()), Err(ExtrasError::DuplicateKey));

    let unsorted_desc = format!(
        "{head}\
         desc\tnds\t{hash}\t100\t50\t1\tshards=256;max_raw=100;max_z=50;with_desc=1;with_shots=0\n\
         desc\t3ds\t{hash}\t100\t50\t1\tshards=256;max_raw=100;max_z=50;with_desc=1;with_shots=0\n"
    );
    assert_eq!(StoreIndex::parse(unsorted_desc.as_bytes()), Err(ExtrasError::UnsortedKeys));

    let unknown_desc_extra = format!(
        "{head}desc\t3ds\t{hash}\t100\t50\t1\tshards=256;max_raw=100;max_z=50;with_desc=1;with_shots=0;tag=v1\n"
    );
    assert!(StoreIndex::parse(unknown_desc_extra.as_bytes()).is_ok());
}

#[test]
fn shots_tables_decode_gzip_verify_hash_and_binary_search() {
    let raw_3ds = "title\tfolder\tcount\n\
                   0004000000010000\tbase\t3\n\
                   0004000000020000\tvirtual-console\t5\n";
    let gz_3ds = pack_gzip(raw_3ds.as_bytes());
    let sha_3ds: [u8; 32] = Sha256::digest(raw_3ds.as_bytes()).into();
    let table_3ds = ShotsTable::parse_3ds_gz(&gz_3ds, Some(&sha_3ds)).unwrap();
    assert_eq!(table_3ds.len(), 2);
    assert_eq!(
        table_3ds.lookup("0004000000020000"),
        Some(ShotPointer { folder: ShotFolder::VirtualConsole, count: 5, target_id: "0004000000020000".into() })
    );
    assert_eq!(table_3ds.lookup("0004000000015000"), None);

    let mut wrong_sha = sha_3ds;
    wrong_sha[0] ^= 0xFF;
    assert_eq!(ShotsTable::parse_3ds_gz(&gz_3ds, Some(&wrong_sha)), Err(ExtrasError::HashMismatch));

    let raw_dsi = "code\tfolder\tcount\ttitle\n\
                   K4GE\tdsiware\t4\t000480044B344745\n\
                   K9PE\tdsiware\t2\t000480044B395045\n";
    let gz_dsi = pack_gzip(raw_dsi.as_bytes());
    let sha_dsi: [u8; 32] = Sha256::digest(raw_dsi.as_bytes()).into();
    let table_dsi = ShotsTable::parse_dsi_gz(&gz_dsi, Some(&sha_dsi)).unwrap();
    assert_eq!(table_dsi.len(), 2);
    assert_eq!(
        table_dsi.lookup("K4GE"),
        Some(ShotPointer { folder: ShotFolder::Dsiware, count: 4, target_id: "000480044B344745".into() })
    );
    assert_eq!(table_dsi.lookup("ZZZZ"), None);

    let bomb = pack_gzip(&vec![b'A'; MAX_SHOTS_RAW_BYTES + 1024]);
    assert!(bomb.len() <= MAX_SHOTS_PACKED_BYTES);
    assert_eq!(ShotsTable::parse_3ds_gz(&bomb, None), Err(ExtrasError::TooLarge));
}
