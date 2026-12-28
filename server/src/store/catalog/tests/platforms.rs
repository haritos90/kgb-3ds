//! Tests for StorePlatform metadata directory and RetroTable parsing.

use miniz_oxide::deflate::compress_to_vec;
use sha2::{Digest, Sha256};

use super::super::super::details::ShotLayout;
use super::super::super::extras::ExtrasError;
use super::super::{MAX_RETRO_RAW_BYTES, RetroRow, RetroTable, StorePlatform};

fn pack_gzip(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1F, 0x8B, 8, 0, 0, 0, 0, 0, 2, 0xFF];
    out.extend(compress_to_vec(raw, 9));
    out.extend(crc32fast::hash(raw).to_le_bytes());
    out.extend((raw.len() as u32).to_le_bytes());
    out
}

#[test]
fn primary_and_secondary_platforms_keep_exact_order_and_keys() {
    let primary_keys: Vec<&str> = StorePlatform::PRIMARY.iter().map(|plat| plat.key()).collect();
    assert_eq!(
        primary_keys,
        ["3ds", "ds", "gba", "gb", "gbc", "nes", "snes", "md", "sms", "gg", "pce", "psx", "arcade"]
    );
    let secondary_keys: Vec<&str> = StorePlatform::SECONDARY.iter().map(|plat| plat.key()).collect();
    assert_eq!(
        secondary_keys,
        ["vb", "fds", "ngp", "ngpc", "ws", "wsc", "a2600", "a7800", "lynx", "32x", "megacd", "sg1000", "n64"]
    );
    assert_eq!(StorePlatform::ALL.len(), 26);
    assert!(StorePlatform::PRIMARY.iter().all(|plat| plat.is_primary()));
    assert!(StorePlatform::SECONDARY.iter().all(|plat| !plat.is_primary()));

    for plat in StorePlatform::ALL {
        assert_eq!(StorePlatform::from_key(plat.key()), Some(plat), "{}", plat.key());
        assert_eq!(StorePlatform::from_key(&plat.key().to_ascii_uppercase()), Some(plat));
    }
    assert_eq!(StorePlatform::from_key("nds"), Some(StorePlatform::DsAndDsi));
    assert_eq!(StorePlatform::from_key("dsi"), Some(StorePlatform::DsAndDsi));
    assert_eq!(StorePlatform::from_key("fbneo"), Some(StorePlatform::Arcade));
    assert_eq!(StorePlatform::from_key("mame2003"), Some(StorePlatform::Arcade));
    assert_eq!(StorePlatform::from_key("mame2000"), Some(StorePlatform::Arcade));
    assert_eq!(StorePlatform::from_key("sg"), Some(StorePlatform::Sg1000));
    assert_eq!(StorePlatform::from_key("sg1000"), Some(StorePlatform::Sg1000));
    assert_eq!(StorePlatform::from_key("fds"), Some(StorePlatform::Fds));
    assert_eq!(StorePlatform::from_key(""), None);
    assert_eq!(StorePlatform::from_key("unknown"), None);
    assert_eq!(StorePlatform::from_key("3ds "), None);
}

#[test]
fn platform_metadata_flags_tables_shards_and_layouts_match_rules() {
    let kgg5: Vec<StorePlatform> = StorePlatform::ALL.into_iter().filter(|plat| plat.uses_native_kgg5()).collect();
    assert_eq!(kgg5, [StorePlatform::ThreeDs, StorePlatform::DsAndDsi]);

    let new_3ds: Vec<StorePlatform> = StorePlatform::ALL.into_iter().filter(|plat| plat.needs_new_3ds()).collect();
    assert_eq!(
        new_3ds,
        [StorePlatform::PlayStation, StorePlatform::Arcade, StorePlatform::Sega32x, StorePlatform::N64]
    );

    assert_eq!(StorePlatform::ThreeDs.shot_layout(), ShotLayout::Ctr);
    assert_eq!(StorePlatform::DsAndDsi.shot_layout(), ShotLayout::Ds);
    for plat in StorePlatform::ALL.into_iter().skip(2) {
        assert_eq!(plat.shot_layout(), ShotLayout::Auto, "{}", plat.key());
    }

    assert_eq!(StorePlatform::ThreeDs.retro_table_keys(), &[] as &[&str]);
    assert_eq!(StorePlatform::ThreeDs.extras_shard_keys(), &["3ds"]);
    assert_eq!(StorePlatform::DsAndDsi.retro_table_keys(), &["nds", "dsi"]);
    assert_eq!(StorePlatform::DsAndDsi.extras_shard_keys(), &["nds", "dsi"]);
    assert_eq!(StorePlatform::Nes.retro_table_keys(), &["nes", "fds"]);
    assert_eq!(StorePlatform::Nes.extras_shard_keys(), &["nes", "fds"]);
    assert_eq!(StorePlatform::Arcade.retro_table_keys(), &["fbneo", "mame2003", "mame2000"]);
    assert_eq!(StorePlatform::Arcade.extras_shard_keys(), &["fbneo", "mame2003", "mame2000"]);
    assert_eq!(StorePlatform::Sg1000.retro_table_keys(), &["sg1000"]);
    assert_eq!(StorePlatform::Sg1000.extras_shard_keys(), &["sg1000"]);
    assert_eq!(StorePlatform::Fds.retro_table_keys(), &["fds"]);
    assert_eq!(StorePlatform::Gba.retro_table_keys(), &["gba"]);

    assert!(StorePlatform::DsAndDsi.matches_platform_key("nds"));
    assert!(StorePlatform::DsAndDsi.matches_platform_key("DSI"));
    assert!(!StorePlatform::Nes.matches_platform_key("fds"));
    assert!(StorePlatform::Fds.matches_platform_key("fds"));
    assert!(!StorePlatform::Fds.matches_platform_key("nes"));
    assert!(StorePlatform::Arcade.matches_platform_key("fbneo"));
    assert!(StorePlatform::Arcade.matches_platform_key("mame2003"));
    assert!(StorePlatform::Arcade.matches_platform_key("mame2000"));
    assert!(StorePlatform::Sg1000.matches_platform_key("sg1000"));
    assert!(StorePlatform::Sg1000.matches_platform_key("sg"));
}

#[test]
fn retro_table_parses_gz_verifies_hash_and_rejects_unsafe_rows() {
    let raw = concat!(
        "key\tname\tregion\tyear\tpublisher\tis_hack\tproduct\tbox_url\tsnap_url\n",
        "bpee\tCobalt Drift\tUSA\t2004\tHarbor Labs\t0\tAGB-BPEE\thttps://example.org/box/bpee.png\thttps://example.org/snap/bpee.png\n",
        "88dab27f\tPebble Remix\tEUR\t2006\t\t1\t\t\t\n",
    );
    let gz = pack_gzip(raw.as_bytes());
    let sha: [u8; 32] = Sha256::digest(raw.as_bytes()).into();
    let table = RetroTable::parse_gz("gba", &gz, Some(&sha)).unwrap();
    assert_eq!(table.platform(), "gba");
    assert_eq!(table.len(), 2);
    assert!(!table.is_empty());

    let first = table.lookup("BPEE").unwrap();
    assert_eq!(
        first.to_owned(),
        RetroRow {
            key: "bpee".into(),
            name: "Cobalt Drift".into(),
            region: "USA".into(),
            year: Some(2004),
            publisher: "Harbor Labs".into(),
            is_hack: false,
            product: Some("AGB-BPEE".into()),
            box_url: Some("https://example.org/box/bpee.png".into()),
            snap_url: Some("https://example.org/snap/bpee.png".into()),
            ..RetroRow::default()
        }
    );
    assert!(table.lookup("88dab27f").unwrap().is_hack());
    assert!(table.lookup("missing").is_none());

    let mut bad_sha = sha;
    bad_sha[0] ^= 0xFF;
    assert_eq!(RetroTable::parse_gz("gba", &gz, Some(&bad_sha)), Err(ExtrasError::HashMismatch));

    let bad_cases = [
        ("bad\theader\n", ExtrasError::BadHeader),
        ("key\tname\tbox_url\na1\tCobalt\thttp://example.org/a.png\n", ExtrasError::InvalidUrl),
        ("key\tname\tsnap_url\na1\tCobalt\thttps://127.0.0.1/a.png\n", ExtrasError::InvalidUrl),
        ("key\tname\tsnap_url\na1\tCobalt\thttps://example.org/../secret.png\n", ExtrasError::InvalidUrl),
        ("key\tname\tyear\na1\tCobalt\t1800\n", ExtrasError::OutOfBounds),
        ("key\tname\na1\tCobalt\na1\tDuplicate\n", ExtrasError::DuplicateKey),
        ("key\tname\na1\tCobalt\u{202E}Evil\n", ExtrasError::InvalidText),
        ("key\tname\tis_hack\na1\tCobalt\tmaybe\n", ExtrasError::MalformedRow),
    ];
    for (tsv, want) in bad_cases {
        assert_eq!(RetroTable::parse_tsv("gba", tsv), Err(want), "{tsv:?}");
    }

    let bomb = pack_gzip(&vec![b'a'; MAX_RETRO_RAW_BYTES + 1024]);
    assert_eq!(RetroTable::parse_gz("gba", &bomb, None), Err(ExtrasError::TooLarge));
}
