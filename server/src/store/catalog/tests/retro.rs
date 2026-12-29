//! Regression tests for real upstream retro tables and URL hardening.

use super::super::super::extras::ExtrasError;
use super::super::{CatalogView, RetroRow, RetroTable, StorePlatform};

#[test]
fn real_upstream_cartridge_disc_arcade_and_hacks_headers_parse() {
    // Cartridge table schema with 34-byte multi-word region.
    let cart = concat!(
        "code\tcrc\tsize\tname\tregion\trev\ttags\tyear\tpublisher\tgenres\tplayers\tkinds\n",
        "BPEE\t88dab27f\t16777216\tCobalt Drift\tJapan,Europe,Australia,New Zealand\tRev 1\tProto\t2004\tHarbor Labs\taction|rpg\t2\tbts\n",
    );
    let parsed_cart = RetroTable::parse_tsv("sg1000", cart).unwrap();
    assert_eq!(parsed_cart.len(), 1);
    let row = parsed_cart.lookup("88dab27f").unwrap();
    assert_eq!(row.name(), "Cobalt Drift");
    assert_eq!(row.code(), Some("BPEE"));
    assert_eq!(row.size(), Some(16_777_216));
    assert_eq!(row.region(), "Japan,Europe,Australia,New Zealand");
    assert_eq!(row.rev(), "Rev 1");
    assert_eq!(row.tags(), "Proto");
    assert_eq!(row.year(), Some(2004));
    assert_eq!(row.publisher(), "Harbor Labs");
    assert_eq!(row.genres(), "action|rpg");
    assert_eq!(row.players(), Some(2));
    assert!(row.thumb_kinds().has_box() && row.thumb_kinds().has_title() && row.thumb_kinds().has_snap());
    assert!(!row.is_hack());

    // Optical disc PSX schema.
    let disc = concat!(
        "serial\tdisc\tname\tregion\trev\ttags\tyear\tpublisher\tgenres\tplayers\tkinds\n",
        "SLES-01234-d2\t2\tHarbor Saga\tEurope\t\t\t1999\tAnchor Games\trpg\t1\tb\n",
    );
    let parsed_disc = RetroTable::parse_tsv("psx", disc).unwrap();
    let psx_row = parsed_disc.lookup("sles-01234-d2").unwrap();
    assert_eq!(psx_row.name(), "Harbor Saga");
    assert_eq!(psx_row.disc(), Some("2"));
    assert!(psx_row.thumb_kinds().has_box() && !psx_row.thumb_kinds().has_snap());

    // Arcade schema with uncertain and ranged years.
    let arcade = concat!(
        "romset\tname\tyear\tpublisher\tkinds\n",
        "mslug\tCopper Slug\t1996\tIron Works\tbts\n",
        "unk1\tMystery Run\t???\t\t\n",
        "unk2\tDecade Run\t198?\t\tb\n",
        "rng1\tLong Run\t1988-2021\t\ts\n",
        "iso1\tDated Run\t2019-12-16\t\tt\n",
        "qmk1\tApprox Run\t1980?\t\t\n",
        "rng2\tUnknown Range\t201?-2015\t\t\n",
    );
    let parsed_arc = RetroTable::parse_tsv("fbneo", arcade).unwrap();
    assert_eq!(parsed_arc.len(), 7);
    assert_eq!(parsed_arc.lookup("unk1").unwrap().year(), None);
    assert_eq!(parsed_arc.lookup("unk2").unwrap().year(), None);
    assert_eq!(parsed_arc.lookup("rng1").unwrap().year(), Some(1988));
    assert_eq!(parsed_arc.lookup("iso1").unwrap().year(), Some(2019));
    assert_eq!(parsed_arc.lookup("qmk1").unwrap().year(), Some(1980));
    assert_eq!(parsed_arc.lookup("rng2").unwrap().year(), None);

    // Separate hacks table marks rows as modified builds.
    let hacks = concat!(
        "md5\tcode\tkind\tname\tsrc\n",
        "0123456789ab\tBPEE\thack\tCobalt Remix\tlr\n",
        "fedcba987654\t\thomebrew\tPebble Demo\tra\n",
    );
    let parsed_hacks = RetroTable::parse_tsv("gba-hacks", hacks).unwrap();
    assert_eq!(parsed_hacks.len(), 2);
    let h1 = parsed_hacks.lookup("0123456789ab").unwrap();
    assert!(h1.is_hack());
    assert_eq!(h1.code(), Some("BPEE"));
    assert_eq!(h1.hack_kind(), "hack");
    assert_eq!(h1.hack_src(), "lr");

    // Merging hacks into base keeps unique marked rows.
    let merged = parsed_cart.with_hacks(&parsed_hacks);
    assert_eq!(merged.len(), 3);
    assert!(!merged.lookup("88dab27f").unwrap().is_hack());
    assert!(merged.lookup("0123456789ab").unwrap().is_hack());
    assert!(merged.ram_bytes() < 512);
}

#[test]
fn retro_table_rejects_case_duplicate_keys_and_hardened_unsafe_urls() {
    let case_dup = "key\tname\nbpee\tAlpha\nBPEE\tBeta\n";
    assert_eq!(RetroTable::parse_tsv("gba", case_dup), Err(ExtrasError::DuplicateKey));

    for bad_url in [
        "https://100.64.0.1/shot.png",
        "https://240.0.0.1/shot.png",
        "https://198.18.0.1/shot.png",
        "https://example..com/shot.png",
        "https://example.org/%252e%252e/secret.png",
        "https://example.org/shot.png?x=1#../../evil",
        "HTTPS://example.org/shot.png",
    ] {
        let tsv = format!("key\tname\tsnap_url\na1\tCobalt\t{bad_url}\n");
        assert_eq!(RetroTable::parse_tsv("gba", &tsv), Err(ExtrasError::InvalidUrl), "{bad_url:?}");
    }
}

#[test]
fn retro_table_tracks_per_row_source_table_across_merges_and_hacks() {
    let row = |key: &str, name: &str| RetroRow { key: key.into(), name: name.into(), ..RetroRow::default() };

    let single = RetroTable::from_rows("gba", &[row("g1", "Cobalt Drift")]);
    assert_eq!(single.source_table(0), "gba");
    assert_eq!(single.source_table(99), "gba");

    // Empty base and duplicate keys preserve exact source ranges.
    let empty_fb = RetroTable::from_rows("fbneo", &[]);
    let fb = RetroTable::from_rows("fbneo", &[row("f1", "Harbor Run"), row("dup", "Shared One")]);
    let m2003 = RetroTable::from_rows("mame2003", &[row("DUP", "Dup Skip"), row("m3", "Pebble Circuit")]);
    let m2000 = RetroTable::from_rows("mame2000", &[row("m0", "Boreal Strike")]);
    let merged = RetroTable::merged("arcade", &[empty_fb, fb, m2003, m2000]);
    let sources: Vec<&str> = (0..merged.len()).map(|idx| merged.source_table(idx)).collect();
    assert_eq!(sources, ["fbneo", "fbneo", "mame2003", "mame2000"]);
    assert_eq!(merged.source_table(merged.len()), "arcade");

    // CatalogEntryRef exposes the same per-row source table.
    let view = CatalogView::build(StorePlatform::Arcade, &merged, None, &[]);
    let entry_sources: Vec<&str> = view.iter().map(super::super::CatalogEntryRef::source_table).collect();
    assert_eq!(entry_sources, ["fbneo", "fbneo", "mame2003", "mame2000"]);

    // Nested merges and with_hacks preserve prior source spans.
    let hacks = RetroTable::from_rows("fbneo-hacks", &[row("h1", "Harbor Remix")]);
    let with_hacks = merged.with_hacks(&hacks);
    let hack_sources: Vec<&str> = (0..with_hacks.len()).map(|idx| with_hacks.source_table(idx)).collect();
    assert_eq!(hack_sources, ["fbneo", "fbneo", "mame2003", "mame2000", "fbneo-hacks"]);
}
