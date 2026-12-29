//! Tests for screenshot provenance resolution and on-demand shard coordinates.

use sha2::{Digest, Sha256};

use super::super::super::details::ShotLayout;
use super::super::super::extras::ExtrasError;
use super::super::super::extras::index::{ShotsTable, StoreIndex};
use super::super::super::extras::shard::{ShotFolder, ShotPointer};
use super::super::{
    RetroMedia, ShotKind, ShotSources, StorePlatform, expand_dsdb_url, layout_for_platform_key, resolve_desc_shard,
    resolve_desc_shard_for_key, resolve_shots, sanitize_safe_key,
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
