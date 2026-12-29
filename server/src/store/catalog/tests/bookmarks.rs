//! Tests for cross-platform Play-Later bookmark set and legacy migration.

use std::fmt::Write;

use super::super::{BookmarkError, BookmarkKey, Bookmarks, MAX_BOOKMARKS, StorePlatform};

#[test]
fn bookmark_key_canonicalizes_parses_legacy_and_rejects_malformed() {
    let ctr = BookmarkKey::new("3DS", "0004000000055D00").unwrap();
    assert_eq!(ctr.to_string(), "3ds:0004000000055d00");
    let gba = BookmarkKey::for_platform(StorePlatform::Gba, "BPEE").unwrap();
    assert_eq!(gba.to_string(), "gba:bpee");
    let psx = BookmarkKey::parse("PSX:SLUS-00594\r").unwrap();
    assert_eq!(psx.to_string(), "psx:slus-00594");
    let psx_dot = BookmarkKey::for_platform(StorePlatform::PlayStation, "SLUS_007.07").unwrap();
    assert_eq!(psx_dot.to_string(), "psx:slus_007.07");

    // Legacy bare 16-hex Title ID parses as 3ds:<lower_hex>.
    assert_eq!(BookmarkKey::parse("0004000000055D00"), Some(ctr.clone()));
    assert_eq!(BookmarkKey::parse("0004000000055d00\r"), Some(ctr.clone()));
    // Legacy play-later.txt tab-separated row also migrates cleanly.
    assert_eq!(BookmarkKey::parse("0004000000055D00\t1700000000\tCobalt Drift"), Some(ctr));

    for bad in [
        "",
        "   ",
        ":bpee",
        "gba:",
        "gba:a:b",
        "../evil:bpee",
        "gba:../evil",
        "gba:.leading",
        "gba:trailing.",
        "gba:mid..dot",
        "gba:..",
        "gba:bp\x07ee",
        "gba:bp\u{202E}ee",
        "gba:bp ee",
        "gba:bpee\t123",
        "0004000000055D0",
        "0004000000055D00\tnotnum\tName",
        "0004000000055D00\t123\tBad\x07Name",
        "not-a-title-id",
    ] {
        assert_eq!(BookmarkKey::parse(bad), None, "{bad:?}");
    }
}

#[test]
fn bookmarks_set_adds_removes_counts_and_serializes_deterministically() {
    let mut set = Bookmarks::new();
    assert!(set.is_empty());
    assert_eq!(set.serialize(), "");

    let psx = BookmarkKey::new("psx", "slus-00594").unwrap();
    let ctr = BookmarkKey::new("3ds", "0004000000055d00").unwrap();
    let gba = BookmarkKey::new("gba", "bpee").unwrap();
    let nds = BookmarkKey::new("nds", "amce").unwrap();

    assert_eq!(set.add(psx.clone()), Ok(true));
    assert_eq!(set.add(ctr.clone()), Ok(true));
    assert_eq!(set.add(gba.clone()), Ok(true));
    assert_eq!(set.add(nds.clone()), Ok(true));
    // Re-adding an existing bookmark is idempotent.
    assert_eq!(set.add(BookmarkKey { platform: "GBA".into(), key: "BPEE".into() }), Ok(false));
    assert_eq!(set.len(), 4);

    assert!(set.contains(&ctr));
    assert!(set.contains(&BookmarkKey { platform: "PSX".into(), key: "SLUS-00594".into() }));
    assert_eq!(set.count_for_platform("gba"), 1);
    assert_eq!(set.count_for_platform("GBA"), 1);
    assert_eq!(set.count_for_platform("snes"), 0);
    assert_eq!(set.count_for_store_platform(StorePlatform::DsAndDsi), 1);

    let serialized = set.serialize();
    assert_eq!(serialized, "3ds:0004000000055d00\ngba:bpee\nnds:amce\npsx:slus-00594\n");
    assert!(!serialized.contains('\r'));
    assert_eq!(Bookmarks::parse(&serialized), set);

    let ordered: Vec<String> = set.iter().map(ToString::to_string).collect();
    assert_eq!(ordered, ["3ds:0004000000055d00", "gba:bpee", "nds:amce", "psx:slus-00594"]);
    let borrowed: Vec<&BookmarkKey> = (&set).into_iter().collect();
    assert_eq!(borrowed.len(), 4);

    assert!(set.remove(&gba));
    assert!(!set.remove(&gba));
    assert!(!set.contains(&gba));
    assert_eq!(set.len(), 3);

    // Direct invalid struct is refused cleanly.
    assert_eq!(set.add(BookmarkKey { platform: "../bad".into(), key: "x".into() }), Err(BookmarkError::InvalidKey));
}

#[test]
fn bookmarks_enforces_cap_and_skips_corrupt_lines_safely() {
    let mixed = concat!(
        "\n",
        "bad line\n",
        "gba:bp\x00ee\n",
        "0004000000055D00\r\n",
        "gba:BPEE\n",
        "gba:bpee\n",
        "psx:SLUS-00594\n",
        "0004000000010000\t1700000000\tLantern Echo\n",
        "evil:../escape\n",
    );
    let parsed = Bookmarks::parse(mixed);
    assert_eq!(parsed.serialize(), "3ds:0004000000010000\n3ds:0004000000055d00\ngba:bpee\npsx:slus-00594\n");

    // Cap enforcement on add and parse.
    let mut full = Bookmarks::new();
    for idx in 0..MAX_BOOKMARKS {
        let key = BookmarkKey::new("gba", &format!("k{idx:04}")).unwrap();
        assert_eq!(full.add(key), Ok(true));
    }
    assert_eq!(full.len(), MAX_BOOKMARKS);
    // Existing entry still returns Ok(false) when full.
    assert_eq!(full.add(BookmarkKey::new("gba", "k0000").unwrap()), Ok(false));
    // New entry past MAX_BOOKMARKS fails with Full.
    assert_eq!(full.add(BookmarkKey::new("gba", "overflow").unwrap()), Err(BookmarkError::Full));

    let mut huge = String::new();
    for idx in 0..(MAX_BOOKMARKS + 50) {
        writeln!(huge, "snes:item{idx:04}").unwrap();
    }
    let capped = Bookmarks::parse(&huge);
    assert_eq!(capped.len(), MAX_BOOKMARKS);

    // Leading UTF-8 BOM preserves the first bookmark line.
    let bom = Bookmarks::parse("\u{FEFF}0004000000055D00\n0004000000010000\n");
    assert_eq!(bom.len(), 2);

    // FDS, SG-1000 and MAME bookmarks count once per platform.
    let mut multi = Bookmarks::new();
    multi.add(BookmarkKey::new("fds", "11223344").unwrap()).unwrap();
    multi.add(BookmarkKey::new("sg1000", "00ed3970").unwrap()).unwrap();
    multi.add(BookmarkKey::new("mame2003", "1941").unwrap()).unwrap();
    assert_eq!(multi.count_for_store_platform(StorePlatform::Fds), 1);
    assert_eq!(multi.count_for_store_platform(StorePlatform::Nes), 0);
    assert_eq!(multi.count_for_store_platform(StorePlatform::Sg1000), 1);
    assert_eq!(multi.count_for_store_platform(StorePlatform::Arcade), 1);
    let total: usize = StorePlatform::ALL.into_iter().map(|plat| multi.count_for_store_platform(plat)).sum();
    assert_eq!(total, 3);
}
