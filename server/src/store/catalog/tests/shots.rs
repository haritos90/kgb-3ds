//! Tests for screenshot provenance resolution and on-demand shard coordinates.

use sha2::{Digest, Sha256};

use super::super::super::details::ShotLayout;
use super::super::super::extras::ExtrasError;
use super::super::super::extras::index::{ShotsTable, StoreIndex};
use super::super::super::extras::shard::{ShotFolder, ShotPointer};
use super::super::{
    CatalogView, ResolvedShot, RetroMedia, RetroRow, RetroTable, ShotKind, ShotSources, StorePlatform, ThumbKinds,
    expand_dsdb_url, layout_for_platform_key, resolve_desc_shard, resolve_desc_shard_for_key, resolve_shots,
    sanitize_safe_key,
};
use crate::bytes::hex;

const SAMPLE_COMMIT: &str = "657f94d9c57ffab3fd653d11ac0364120f9ddb35";
const DSDB_TPL: &str =
    "https://raw.githubusercontent.com/ghost-land/3dsdb/{commit}/db/3ds/{folder}/{id}/screenshots/screenshot_{n}.jpg";

fn sample_index(with_template: bool) -> StoreIndex {
    let h1 = hex(&Sha256::digest(b"m1")).to_ascii_lowercase();
    let h2 = hex(&Sha256::digest(b"m2")).to_ascii_lowercase();
    let h3 = hex(&Sha256::digest(b"m3")).to_ascii_lowercase();
    let h4 = hex(&Sha256::digest(b"m4")).to_ascii_lowercase();
    let tpl = if with_template { DSDB_TPL } else { "" };
    let body = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700000000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t{tpl}\n\
         desc\t3ds\t{h1}\t1000\t500\t10\tshards=256;max_raw=500;max_z=250;with_desc=10;with_shots=5\n\
         desc\tdsi\t{h2}\t1000\t500\t10\tshards=256;max_raw=500;max_z=250;with_desc=10;with_shots=5\n\
         desc\tfbneo\t{h3}\t1000\t500\t10\tshards=256;max_raw=500;max_z=250;with_desc=10;with_shots=0\n\
         desc\tnds\t{h4}\t1000\t500\t10\tshards=256;max_raw=500;max_z=250;with_desc=10;with_shots=0\n"
    );
    StoreIndex::parse(body.as_bytes()).unwrap()
}

#[test]
fn layout_provenance_and_shots_tables_resolve_3ds_dsi_and_retro_media() {
    assert_eq!(layout_for_platform_key("3ds"), ShotLayout::Ctr);
    assert_eq!(layout_for_platform_key("ds"), ShotLayout::Ds);
    assert_eq!(layout_for_platform_key("nds"), ShotLayout::Ds);
    assert_eq!(layout_for_platform_key("DSI"), ShotLayout::Ds);
    assert_eq!(layout_for_platform_key("gba"), ShotLayout::Auto);
    assert_eq!(layout_for_platform_key("unknown"), ShotLayout::Auto);

    let index = sample_index(true);
    let shots_3ds = ShotsTable::parse_3ds_tsv("title\tfolder\tcount\n0004000000010000\tbase\t2\n").unwrap();
    let resolved_3ds = resolve_shots(
        StorePlatform::ThreeDs,
        "0004000000010000",
        &ShotSources { index: Some(&index), shots_table: Some(&shots_3ds), ..ShotSources::default() },
    );
    assert_eq!(resolved_3ds.len(), 2);
    assert_eq!(resolved_3ds[0].layout, ShotLayout::Ctr);
    assert_eq!(resolved_3ds[0].kind, ShotKind::Screenshot);
    assert_eq!(
        resolved_3ds[0].url,
        format!(
            "https://raw.githubusercontent.com/ghost-land/3dsdb/{SAMPLE_COMMIT}/db/3ds/base/0004000000010000/screenshots/screenshot_1.jpg"
        )
    );
    assert_eq!(resolved_3ds[1].clone().into_shot().layout, ShotLayout::Ctr);

    // DSi lookup accepts lowercase code and emits Ds layout.
    let shots_dsi =
        ShotsTable::parse_dsi_tsv("code\tfolder\tcount\ttitle\nK4GE\tdsiware\t2\t000480044B344745\n").unwrap();
    let resolved_dsi = resolve_shots(
        StorePlatform::DsAndDsi,
        "k4ge",
        &ShotSources { index: Some(&index), shots_table: Some(&shots_dsi), ..ShotSources::default() },
    );
    assert_eq!(resolved_dsi.len(), 2);
    assert_eq!(resolved_dsi[0].layout, ShotLayout::Ds);
    assert_eq!(
        resolved_dsi[1].url,
        format!(
            "https://raw.githubusercontent.com/ghost-land/3dsdb/{SAMPLE_COMMIT}/db/3ds/dsiware/000480044B344745/screenshots/screenshot_2.jpg"
        )
    );

    // Retro media resolves under Auto and drops unsafe links.
    let retro_ok = resolve_shots(
        StorePlatform::Gba,
        "bpee",
        &ShotSources {
            retro: RetroMedia {
                box_url: Some("https://example.org/box/bpee.png"),
                snap_url: Some("https://example.org/snap/bpee.png"),
                ..RetroMedia::default()
            },
            ..ShotSources::default()
        },
    );
    assert_eq!(retro_ok.len(), 2);
    assert_eq!((retro_ok[0].kind, retro_ok[0].layout), (ShotKind::Snap, ShotLayout::Auto));
    assert_eq!((retro_ok[1].kind, retro_ok[1].layout), (ShotKind::BoxArt, ShotLayout::Auto));

    // DS box art stays Auto so covers stay unsplit.
    let ds_box = resolve_shots(
        StorePlatform::DsAndDsi,
        "amce",
        &ShotSources {
            retro: RetroMedia {
                box_url: Some("https://example.org/box/amce.png"),
                snap_url: Some("https://example.org/snap/amce.png"),
                ..RetroMedia::default()
            },
            ..ShotSources::default()
        },
    );
    assert_eq!(ds_box.len(), 2);
    assert_eq!((ds_box[0].kind, ds_box[0].layout), (ShotKind::Snap, ShotLayout::Ds));
    assert_eq!((ds_box[1].kind, ds_box[1].layout), (ShotKind::BoxArt, ShotLayout::Auto));

    let retro_bad = resolve_shots(
        StorePlatform::Gba,
        "bpee",
        &ShotSources {
            retro: RetroMedia {
                box_url: Some("http://example.org/insecure.png"),
                snap_url: Some("https://192.168.1.20/local.png"),
                ..RetroMedia::default()
            },
            ..ShotSources::default()
        },
    );
    assert!(retro_bad.is_empty());
}

#[test]
fn dsdb_template_and_safe_key_sanitizer_reject_traversal_and_injection() {
    assert_eq!(sanitize_safe_key("0004000000055D00"), Some("0004000000055D00"));
    assert_eq!(sanitize_safe_key("slus-00594"), Some("slus-00594"));
    assert_eq!(sanitize_safe_key("SLUS_007.07"), Some("SLUS_007.07"));
    for bad in [
        "",
        ".leading",
        "trailing.",
        "mid..dot",
        "..",
        "../etc/passwd",
        "K4GE/../../x",
        "K4GE?token=1",
        "K4GE#frag",
        "K4GE&x=1",
        "K4GE%2e%2e",
        "K4 GE",
        "-lead",
        "bad\x07key",
    ] {
        assert_eq!(sanitize_safe_key(bad), None, "{bad:?}");
    }

    let index = sample_index(true);
    let url = expand_dsdb_url(&index, ShotFolder::Dsiware, "000480044b344745", 1).unwrap();
    assert!(url.contains("/dsiware/000480044B344745/screenshots/screenshot_1.jpg"));

    // Strictly 16-hex Title IDs only; 4-char serials fail.
    for bad_id in ["../evil", "000480044B344745?x=1", "000480044B344745#top", "K4GE", "k4ge", "K4GE/sub", "abc"] {
        assert_eq!(
            expand_dsdb_url(&index, ShotFolder::Dsiware, bad_id, 1),
            Err(ExtrasError::MalformedRow),
            "{bad_id:?}"
        );
    }
    assert_eq!(expand_dsdb_url(&index, ShotFolder::Base, "0004000000010000", 0), Err(ExtrasError::OutOfBounds));
    assert_eq!(expand_dsdb_url(&index, ShotFolder::Base, "0004000000010000", 8), Err(ExtrasError::OutOfBounds));

    // Malicious key never resolves a ShotPointer.
    let ptr = ShotPointer { folder: ShotFolder::Base, count: 1, target_id: "0004000000010000".into() };
    let blocked = resolve_shots(
        StorePlatform::ThreeDs,
        "../escape",
        &ShotSources { index: Some(&index), pointer: Some(&ptr), ..ShotSources::default() },
    );
    assert!(blocked.is_empty());

    // Tampered or unpinned templates in StoreIndex are refused.
    for bad_tpl in [
        "https://127.0.0.1/{commit}/{folder}/{id}/{n}.jpg",
        "https://evil.example/static.jpg",
        "https://evil.example/{id}/{id}/{n}/{n}.jpg?leak={commit}#frag",
        "https://evil.example/{commit}/db/3ds/{folder}/{id}/screenshots/screenshot_{n}.jpg",
    ] {
        let mut bad_index = sample_index(false);
        bad_index.dsdb_url_template = bad_tpl.into();
        assert_eq!(
            expand_dsdb_url(&bad_index, ShotFolder::Base, "0004000000010000", 1),
            Err(ExtrasError::InvalidUrl),
            "{bad_tpl:?}"
        );
    }
}

#[test]
fn desc_shard_resolver_matches_crc32_buckets_and_manifest_platforms() {
    let index = sample_index(true);

    let ctr = resolve_desc_shard(StorePlatform::ThreeDs, "0004000000010200", Some("CTR-P-ABCE"), Some(&index)).unwrap();
    assert_eq!(ctr.pair(), ("3ds", "48"));
    assert_eq!(ctr.lookup_key, "0004000000010200");
    assert_eq!(ctr.bucket, 0x48);
    assert_eq!(ctr.filename, "48.z");
    assert_eq!(ctr.manifest_path(), "desc/3ds/manifest.tsv");
    assert_eq!(ctr.shard_path(), "desc/3ds/48.z");

    // Regional stem picks bucket 34.z while lookup keeps canonical ID.
    let stem =
        resolve_desc_shard(StorePlatform::ThreeDs, "00040000000fc500", Some("CTR-P-BTRE"), Some(&index)).unwrap();
    assert_eq!(stem.pair(), ("3ds", "34"));
    assert_eq!(stem.lookup_key, "00040000000FC500");
    assert_eq!(stem.filename, "34.z");

    let nds = resolve_desc_shard(StorePlatform::DsAndDsi, "amce", None, Some(&index)).unwrap();
    assert_eq!(nds.pair(), ("nds", "87"));
    assert_eq!(nds.lookup_key, "AMCE");

    let dsi = resolve_desc_shard(StorePlatform::DsAndDsi, "K4GE", None, Some(&index)).unwrap();
    assert_eq!(dsi.shard_platform, "dsi");
    assert_eq!(dsi.lookup_key, "K4GE");

    // Z-prefixed DSiWare codes route to desc/dsi.
    let dsi_z = resolve_desc_shard(StorePlatform::DsAndDsi, "Z2AT", None, Some(&index)).unwrap();
    assert_eq!(dsi_z.shard_platform, "dsi");
    assert_eq!(dsi_z.lookup_key, "Z2AT");

    // 16-hex DSiWare Title IDs route to desc/3ds.
    let dsi_tid =
        resolve_desc_shard(StorePlatform::DsAndDsi, "000480044B344745", Some("TWL-N-K4GE"), Some(&index)).unwrap();
    assert_eq!(dsi_tid.shard_platform, "3ds");
    assert_eq!(dsi_tid.lookup_key, "000480044B344745");

    // Arcade defaults to fbneo even without a manifest.
    let arcade = resolve_desc_shard(StorePlatform::Arcade, "mslug", None, Some(&index)).unwrap();
    assert_eq!(arcade.shard_platform, "fbneo");
    let arcade_no_idx = resolve_desc_shard(StorePlatform::Arcade, "mslug", None, None).unwrap();
    assert_eq!(arcade_no_idx.shard_platform, "fbneo");

    // SG-1000 resolves under canonical sg1000 shard key.
    let sg = resolve_desc_shard_for_key("sg1000", "00ed3970", None).unwrap();
    assert_eq!(sg.shard_platform, "sg1000");

    // Unpublished platform returns None when manifest is provided.
    assert_eq!(resolve_desc_shard(StorePlatform::Gba, "88dab27f", None, Some(&index)), None);
    // Without manifest, computes deterministic bucket directly.
    let gba = resolve_desc_shard(StorePlatform::Gba, "88dab27f", None, None).unwrap();
    assert_eq!(gba.shard_platform, "gba");
    assert_eq!(gba.lookup_key, "88dab27f");

    // Explicit shard platform lookup validates platform and key.
    let direct = resolve_desc_shard_for_key("nds", "amce", None).unwrap();
    assert_eq!(direct.pair(), ("nds", "87"));
    assert_eq!(resolve_desc_shard_for_key("../evil", "amce", None), None);
    assert_eq!(resolve_desc_shard_for_key("gba", "../evil", None), None);
}

fn libretro_shots(
    platform: StorePlatform,
    key: &str,
    name: &str,
    code4: Option<&str>,
    source_table: Option<&str>,
    thumb_kinds: ThumbKinds,
) -> Vec<ResolvedShot> {
    let retro = RetroMedia { name: Some(name), code4, source_table, thumb_kinds, ..RetroMedia::default() };
    resolve_shots(platform, key, &ShotSources { retro, ..ShotSources::default() })
}

#[test]
fn libretro_shots_sanitize_special_chars_and_percent_encode_names() {
    let all = ThumbKinds::parse("bts").unwrap();
    let title = "A&B*C/D:E`F\"G<H>I?J\\K|L (USA, Rev 1) 'go!' +1 #2 v1.1~_-\u{00E9}\u{65E5}";
    let shots = libretro_shots(StorePlatform::Gba, "gba-1", title, None, None, all);
    let stem = "A_B_C_D_E_F_G_H_I_J_K_L%20%28USA%2C%20Rev%201%29%20%27go%21%27%20%2B1%20%232%20v1.1~_-%C3%A9%E6%97%A5";
    let base = "https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Game_Boy_Advance/master";
    assert_eq!(shots.len(), 3);
    assert_eq!(shots[0].url, format!("{base}/Named_Snaps/{stem}.png"));
    assert_eq!((shots[0].kind, shots[0].layout), (ShotKind::Snap, ShotLayout::Auto));
    assert_eq!(shots[1].url, format!("{base}/Named_Titles/{stem}.png"));
    assert_eq!((shots[1].kind, shots[1].layout), (ShotKind::Screenshot, ShotLayout::Auto));
    assert_eq!(shots[2].url, format!("{base}/Named_Boxarts/{stem}.png"));
    assert_eq!((shots[2].kind, shots[2].layout), (ShotKind::BoxArt, ShotLayout::Auto));

    // Only requested folders appear in priority order.
    let sub = libretro_shots(
        StorePlatform::Snes,
        "snes-1",
        "Harbor Quest (USA)",
        None,
        None,
        ThumbKinds::parse("bt").unwrap(),
    );
    assert_eq!(sub.len(), 2);
    assert!(sub[0].url.ends_with(
        "/Nintendo_-_Super_Nintendo_Entertainment_System/master/Named_Titles/Harbor%20Quest%20%28USA%29.png"
    ));
    assert!(sub[1].url.ends_with(
        "/Nintendo_-_Super_Nintendo_Entertainment_System/master/Named_Boxarts/Harbor%20Quest%20%28USA%29.png"
    ));
    assert_eq!((sub[0].kind, sub[1].kind), (ShotKind::Screenshot, ShotKind::BoxArt));
}

#[test]
fn libretro_shots_route_dsi_vs_nds_and_map_every_platform() {
    let all = ThumbKinds::parse("bts").unwrap();
    // H/K/Z codes route to the DSi repository.
    for code in ["H4AE", "K4GE", "Z2AT", "h1ab", "k9cd", "z0ef"] {
        let shots = libretro_shots(StorePlatform::DsAndDsi, "dsi-1", "Lantern Ridge", Some(code), None, all);
        assert_eq!(shots.len(), 3, "{code}");
        assert!(shots[0].url.contains("/Nintendo_-_Nintendo_DSi/master/Named_Snaps/Lantern%20Ridge.png"), "{code}");
        assert_eq!((shots[0].kind, shots[0].layout), (ShotKind::Snap, ShotLayout::Ds));
        assert_eq!((shots[1].kind, shots[1].layout), (ShotKind::Screenshot, ShotLayout::Ds));
        assert_eq!((shots[2].kind, shots[2].layout), (ShotKind::BoxArt, ShotLayout::Auto));
    }

    // Fallback uses key when code4 is absent.
    let snap_only = ThumbKinds::parse("s").unwrap();
    let key_dsi = libretro_shots(StorePlatform::DsAndDsi, "K4GE", "Lantern Ridge", None, None, snap_only);
    assert!(key_dsi[0].url.contains("/Nintendo_-_Nintendo_DSi/master/Named_Snaps/"));

    // Standard DS codes and missing codes route to NDS.
    for code in [Some("A2DE"), Some("AMCE"), None] {
        let shots = libretro_shots(StorePlatform::DsAndDsi, "nds-1", "Vesper Vale", code, None, all);
        assert_eq!(shots.len(), 3, "{code:?}");
        assert!(shots[0].url.contains("/Nintendo_-_Nintendo_DS/master/Named_Snaps/Vesper%20Vale.png"));
        assert_eq!(
            (shots[0].layout, shots[1].layout, shots[2].layout),
            (ShotLayout::Ds, ShotLayout::Ds, ShotLayout::Auto)
        );
    }

    let mapped = [
        (StorePlatform::Gba, Some("Nintendo_-_Game_Boy_Advance")),
        (StorePlatform::Gb, Some("Nintendo_-_Game_Boy")),
        (StorePlatform::Gbc, Some("Nintendo_-_Game_Boy_Color")),
        (StorePlatform::Nes, Some("Nintendo_-_Nintendo_Entertainment_System")),
        (StorePlatform::Fds, Some("Nintendo_-_Family_Computer_Disk_System")),
        (StorePlatform::Snes, Some("Nintendo_-_Super_Nintendo_Entertainment_System")),
        (StorePlatform::MegaDrive, Some("Sega_-_Mega_Drive_-_Genesis")),
        (StorePlatform::MasterSystem, Some("Sega_-_Master_System_-_Mark_III")),
        (StorePlatform::GameGear, Some("Sega_-_Game_Gear")),
        (StorePlatform::PcEngine, Some("NEC_-_PC_Engine_-_TurboGrafx_16")),
        (StorePlatform::PlayStation, Some("Sony_-_PlayStation")),
        (StorePlatform::Arcade, Some("FBNeo_-_Arcade_Games")),
        (StorePlatform::VirtualBoy, Some("Nintendo_-_Virtual_Boy")),
        (StorePlatform::NeoGeoPocket, Some("SNK_-_Neo_Geo_Pocket")),
        (StorePlatform::NeoGeoPocketColor, Some("SNK_-_Neo_Geo_Pocket_Color")),
        (StorePlatform::WonderSwan, Some("Bandai_-_WonderSwan")),
        (StorePlatform::WonderSwanColor, Some("Bandai_-_WonderSwan_Color")),
        (StorePlatform::Atari2600, Some("Atari_-_2600")),
        (StorePlatform::Atari7800, Some("Atari_-_7800")),
        (StorePlatform::AtariLynx, Some("Atari_-_Lynx")),
        (StorePlatform::Sega32x, Some("Sega_-_32X")),
        (StorePlatform::Sg1000, Some("Sega_-_SG-1000")),
        (StorePlatform::N64, Some("Nintendo_-_Nintendo_64")),
        (StorePlatform::ThreeDs, None),
        (StorePlatform::SegaCd, None),
    ];
    for (platform, expected_repo) in mapped {
        let shots = libretro_shots(platform, "k1", "Pebble Fox", None, None, snap_only);
        match expected_repo {
            Some(repo) => {
                assert_eq!(shots.len(), 1, "{platform:?}");
                assert_eq!(
                    shots[0].url,
                    format!(
                        "https://raw.githubusercontent.com/libretro-thumbnails/{repo}/master/Named_Snaps/Pebble%20Fox.png"
                    )
                );
            }
            None => assert!(shots.is_empty(), "{platform:?}"),
        }
    }
}

#[test]
fn merged_platforms_route_libretro_shots_by_source_table() {
    let snap = ThumbKinds::parse("s").unwrap();
    let row = |key: &str, name: &str, code: Option<&str>| RetroRow {
        key: key.into(),
        name: name.into(),
        code: code.map(Into::into),
        thumb_kinds: snap,
        ..RetroRow::default()
    };

    // Merged Nes routes NES and FDS rows to distinct repos.
    let nes_tbl = RetroTable::from_rows("nes", &[row("n1", "Amber Spire", None)]);
    let fds_tbl = RetroTable::from_rows("fds", &[row("f1", "Copper Disk", None)]);
    let nes_view = CatalogView::build(StorePlatform::Nes, &RetroTable::merged("nes", &[nes_tbl, fds_tbl]), None, &[]);
    let nes_urls: Vec<String> = nes_view
        .iter()
        .map(|entry| {
            let sources = ShotSources { retro: RetroMedia::from_entry(entry), ..ShotSources::default() };
            resolve_shots(StorePlatform::Nes, entry.key(), &sources)[0].url.clone()
        })
        .collect();
    assert!(nes_urls[0].contains("/Nintendo_-_Nintendo_Entertainment_System/master/Named_Snaps/Amber%20Spire.png"));
    assert!(nes_urls[1].contains("/Nintendo_-_Family_Computer_Disk_System/master/Named_Snaps/Copper%20Disk.png"));

    // Merged Arcade routes FBNeo to FBNeo and MAME2003/MAME2000 to MAME.
    let fb_tbl = RetroTable::from_rows("fbneo", &[row("a1", "Harbor Run", None)]);
    let m3_tbl = RetroTable::from_rows("mame2003", &[row("a2", "Pebble Circuit", None)]);
    let m0_tbl = RetroTable::from_rows("mame2000", &[row("a3", "Boreal Strike", None)]);
    let arc_merged = RetroTable::merged("arcade", &[fb_tbl, m3_tbl, m0_tbl]);
    let arc_view = CatalogView::build(StorePlatform::Arcade, &arc_merged, None, &[]);
    let arc_urls: Vec<String> = arc_view
        .iter()
        .map(|entry| {
            let sources = ShotSources { retro: RetroMedia::from_entry(entry), ..ShotSources::default() };
            resolve_shots(StorePlatform::Arcade, entry.key(), &sources)[0].url.clone()
        })
        .collect();
    assert!(arc_urls[0].contains("/FBNeo_-_Arcade_Games/master/Named_Snaps/Harbor%20Run.png"));
    assert!(arc_urls[1].contains("/MAME/master/Named_Snaps/Pebble%20Circuit.png"));
    assert!(arc_urls[2].contains("/MAME/master/Named_Snaps/Boreal%20Strike.png"));

    // Merged DsAndDsi prioritizes source_table over code4 prefix heuristic.
    let nds_tbl = RetroTable::from_rows("nds", &[row("d1", "Tide Runner", Some("H9ZZ"))]);
    let dsi_tbl = RetroTable::from_rows("dsi", &[row("d2", "Maple Orbit", Some("A9ZZ"))]);
    let ds_view =
        CatalogView::build(StorePlatform::DsAndDsi, &RetroTable::merged("ds", &[nds_tbl, dsi_tbl]), None, &[]);
    let ds_urls: Vec<String> = ds_view
        .iter()
        .map(|entry| {
            let sources = ShotSources { retro: RetroMedia::from_entry(entry), ..ShotSources::default() };
            resolve_shots(StorePlatform::DsAndDsi, entry.key(), &sources)[0].url.clone()
        })
        .collect();
    assert!(ds_urls[0].contains("/Nintendo_-_Nintendo_DS/master/Named_Snaps/Tide%20Runner.png"));
    assert!(ds_urls[1].contains("/Nintendo_-_Nintendo_DSi/master/Named_Snaps/Maple%20Orbit.png"));

    // Hacks source tables strip suffix to target their base repository.
    let fds_hack = libretro_shots(StorePlatform::Nes, "fh1", "Copper Remix", None, Some("fds-hacks"), snap);
    assert!(fds_hack[0].url.contains("/Nintendo_-_Family_Computer_Disk_System/master/Named_Snaps/"));
    let mame_hack = libretro_shots(StorePlatform::Arcade, "mh1", "Circuit Remix", None, Some("mame2003-hacks"), snap);
    assert!(mame_hack[0].url.contains("/MAME/master/Named_Snaps/"));
}

#[test]
fn libretro_shots_reject_unsafe_names_and_deduplicate_explicit_links() {
    let all = ThumbKinds::parse("bts").unwrap();
    let long_name = "a".repeat(420);
    for bad in [
        "",
        "   ",
        ".",
        "..",
        "bad\nline",
        "bad\0null",
        "bad\u{202E}bidi",
        "foo%2ebar",
        "foo%2fbar",
        "foo%5cbar",
        long_name.as_str(),
    ] {
        assert!(libretro_shots(StorePlatform::Gba, "gba-1", bad, None, None, all).is_empty(), "{bad:?}");
    }

    // Explicit URLs come first and deduplicate matching libretro links.
    let synth_snap = "https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Game_Boy_Advance/master/Named_Snaps/Cinder%20Trail.png";
    let custom_box = "https://example.org/box/cinder.png";
    let row = RetroRow {
        key: "gba-9".into(),
        name: "Cinder Trail".into(),
        snap_url: Some(synth_snap.into()),
        box_url: Some(custom_box.into()),
        thumb_kinds: all,
        ..RetroRow::default()
    };
    let table = RetroTable::from_rows("gba", std::slice::from_ref(&row));
    let from_row = resolve_shots(
        StorePlatform::Gba,
        &row.key,
        &ShotSources { retro: RetroMedia::from_row(&row), ..ShotSources::default() },
    );
    let from_ref = resolve_shots(
        StorePlatform::Gba,
        &row.key,
        &ShotSources { retro: RetroMedia::from_ref(table.row(0).unwrap()), ..ShotSources::default() },
    );
    assert_eq!(from_row, from_ref);
    assert_eq!(from_row.len(), 4);
    assert_eq!(from_row[0].url, synth_snap);
    assert_eq!(from_row[1].url, custom_box);
    assert!(from_row[2].url.ends_with("/Named_Titles/Cinder%20Trail.png"));
    assert!(from_row[3].url.ends_with("/Named_Boxarts/Cinder%20Trail.png"));
}
