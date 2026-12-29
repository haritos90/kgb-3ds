//! Retro libretro-thumbnails screenshot resolution, merged routing, and lifecycle guards.

use std::fmt::Write as _;

use server::lock::LockExt;
use server::store::catalog::sync::StoreSources;
use server::store::catalog::sync::loader::ShotsOutcome;
use server::store::catalog::{StorePlatform, ThumbKinds};
use server::store::details::{Shot, ShotLayout};
use ui::model::{Bottom, Key, Top};

use super::games::gamed;
use super::media::{pack_zlib, seed_extras_online};
use super::platforms::{choose_platform, pack_gzip, serve_file, sha_hex};
use super::*;
use crate::nav::store::media::ShotsRequest;
use crate::tests::updates::{extras_signer, retro_signer};

const SAMPLE_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const LIBRETRO_BASE: &str = "https://raw.githubusercontent.com/libretro-thumbnails";

fn png_solid(width: u32, height: u32, shade: u8) -> Vec<u8> {
    let chunk = |tag: &[u8; 4], data: &[u8]| {
        let crc = tag.iter().chain(data).fold(!0u32, |mut acc, &byte| {
            acc ^= u32::from(byte);
            (0..8).for_each(|_| acc = (acc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(acc & 1)));
            acc
        });
        [&(data.len() as u32).to_be_bytes()[..], tag, data, &(!crc).to_be_bytes()].concat()
    };
    let ihdr = [&width.to_be_bytes()[..], &height.to_be_bytes(), &[8, 0, 0, 0, 0]].concat();
    let mut row = vec![shade; width as usize + 1];
    row[0] = 0;
    let idat = pack_zlib(&row.repeat(height as usize));
    [b"\x89PNG\r\n\x1a\n".as_slice(), &chunk(b"IHDR", &ihdr), &chunk(b"IDAT", &idat), &chunk(b"IEND", &[])].concat()
}

fn libretro_url(repo: &str, dir: &str, name: &str) -> String {
    format!("{LIBRETRO_BASE}/{repo}/master/{dir}/{name}.png")
}

fn seed_merged_tables(bench: &Bench, tables: &[(&str, &str)]) {
    let extras_pair = extras_signer();
    let retro_pair = retro_signer();
    let sources = StoreSources::with_keys(Some(*extras_pair.pk), *retro_pair.pk);
    let extras = &sources.extras_base_url;
    let retro = &sources.retro_base_url;

    let mut retro_idx = String::from("table\trows\tsha256\tbytes\tpacked\n");
    for &(name, tsv) in tables {
        let gz = pack_gzip(tsv.as_bytes());
        let rows = tsv.lines().count().saturating_sub(1);
        writeln!(retro_idx, "{name}\t{rows}\t{}\t{}\t{}", sha_hex(tsv.as_bytes()), tsv.len(), gz.len()).unwrap();
        serve_file(bench, &format!("{retro}/tables/{name}.tsv.gz"), gz);
    }
    let retro_sig = retro_pair.sk.sign(retro_idx.as_bytes(), None);
    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700003000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n",
        sha_hex(retro_idx.as_bytes()),
    );
    let store_sig = extras_pair.sk.sign(store_idx.as_bytes(), None);

    serve_file(bench, &format!("{extras}/store.index.tsv"), store_idx.into_bytes());
    serve_file(bench, &format!("{extras}/store.index.tsv.sig"), store_sig.as_ref().to_vec());
    serve_file(bench, &format!("{retro}/tables/index.tsv"), retro_idx.into_bytes());
    serve_file(bench, &format!("{retro}/tables/index.tsv.sig"), retro_sig.as_ref().to_vec());
}

fn select_row(bench: &mut Bench, name: &str) {
    while !panel(bench).position.starts_with("1 ") {
        bench.press(Key::Up);
    }
    for _ in 0..8 {
        if card(bench).name() == name {
            return;
        }
        bench.press(Key::Down);
    }
    panic!("row {name:?} not found");
}

#[test]
fn retro_games_resolve_libretro_png_shots_for_gba_nds_and_dsi() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-media-libretro");
    let (_, dsi_url) = seed_extras_online(&bench);
    let folders = ["Named_Snaps", "Named_Titles", "Named_Boxarts"];
    let gba = folders.map(|dir| libretro_url("Nintendo_-_Game_Boy_Advance", dir, "Cobalt%20Drift"));
    let nds = folders.map(|dir| libretro_url("Nintendo_-_Nintendo_DS", dir, "Starlight%20Chrono"));
    let dsi_snap = libretro_url("Nintendo_-_Nintendo_DSi", "Named_Snaps", "Cobalt%20Rally");
    let (gba_png, ds_png, box_png) = (png_solid(240, 160, 0x80), png_solid(256, 384, 0x60), png_solid(256, 230, 0xA0));
    let mut files = vec![(dsi_url, ds_png.clone()), (dsi_snap.clone(), ds_png.clone())];
    for (set, img) in [(&gba, &gba_png), (&nds, &ds_png)] {
        files.extend([(set[0].clone(), img.clone()), (set[1].clone(), img.clone()), (set[2].clone(), box_png.clone())]);
    }
    bench.fake.serve(files);
    let shown = |case: &mut Bench| match case.screens_at_rest() {
        (top, bot) if matches!(top.body, Top::Picture(_)) => Some(matches!(bot.body, Bottom::Shot(_))),
        _ => None,
    };

    // GBA resolves Snap, Title, and BoxArt PNGs in priority order.
    choose_platform(&mut bench, "GBA");
    list(&mut bench);
    bench.press(Key::X);
    assert_eq!(shown(&mut bench), Some(false));
    assert_eq!(bench.nav.store.media.shots().iter().map(|shot| shot.link.as_str()).collect::<Vec<_>>(), gba);
    bench.press(Key::B);

    // NDS splits Snaps and Titles; BoxArt stays Auto.
    choose_platform(&mut bench, "DS & DSi");
    list(&mut bench);
    select_row(&mut bench, "Starlight Chrono");
    bench.press(Key::X);
    assert_eq!(shown(&mut bench), Some(true));
    let shots = bench.nav.store.media.shots();
    assert_eq!(shots.iter().map(|shot| shot.link.as_str()).collect::<Vec<_>>(), nds);
    let layouts: Vec<_> = shots.iter().map(|shot| shot.layout).collect();
    assert_eq!(layouts, [ShotLayout::Ds, ShotLayout::Ds, ShotLayout::Auto]);
    bench.press(Key::Right);
    bench.press(Key::Right);
    assert_eq!(shown(&mut bench), Some(false));
    bench.press(Key::B);

    // DSi appends Nintendo_DSi libretro snap after 3dsdb shot.
    select_row(&mut bench, "Cobalt Rally");
    bench.press(Key::X);
    assert_eq!(shown(&mut bench), Some(true));
    let dsi = bench.nav.store.media.shots();
    assert_eq!((dsi.len(), dsi[1].link.as_str(), dsi[1].layout), (2, dsi_snap.as_str(), ShotLayout::Ds));
}

#[test]
fn merged_nes_and_arcade_route_libretro_shots_by_source_table() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-media-merged-repos");
    seed_merged_tables(
        &bench,
        &[
            ("fbneo", "key\tname\tregion\tyear\tpublisher\tis_hack\tkinds\nfb1\tHarbor Run\tUSA\t1995\tAnchor\t0\ts\n"),
            ("fds", "key\tname\tregion\tyear\tpublisher\tis_hack\tkinds\nfds1\tCopper Disk\tJPN\t1987\tBoreal\t0\ts\n"),
            (
                "mame2000",
                "key\tname\tregion\tyear\tpublisher\tis_hack\tkinds\nm0\tBoreal Strike\tUSA\t1992\tCoast\t0\ts\n",
            ),
            (
                "mame2003",
                "key\tname\tregion\tyear\tpublisher\tis_hack\tkinds\nm3\tPebble Circuit\tUSA\t1994\tDrift\t0\ts\n",
            ),
            ("nes", "key\tname\tregion\tyear\tpublisher\tis_hack\tkinds\nnes1\tAmber Spire\tUSA\t1989\tHarbor\t0\ts\n"),
        ],
    );
    let nes_snap = libretro_url("Nintendo_-_Nintendo_Entertainment_System", "Named_Snaps", "Amber%20Spire");
    let fds_snap = libretro_url("Nintendo_-_Family_Computer_Disk_System", "Named_Snaps", "Copper%20Disk");
    let fb_snap = libretro_url("FBNeo_-_Arcade_Games", "Named_Snaps", "Harbor%20Run");
    let m3_snap = libretro_url("MAME", "Named_Snaps", "Pebble%20Circuit");
    let m0_snap = libretro_url("MAME", "Named_Snaps", "Boreal%20Strike");
    let img = png_solid(256, 224, 0x70);
    bench.fake.serve(vec![
        (nes_snap.clone(), img.clone()),
        (fds_snap.clone(), img.clone()),
        (fb_snap.clone(), img.clone()),
        (m3_snap.clone(), img.clone()),
        (m0_snap.clone(), img),
    ]);

    // Merged NES routes NES and FDS rows to distinct repos.
    choose_platform(&mut bench, "NES");
    assert_eq!(list(&mut bench).rows.total, 2);
    for (title, expected) in [("Amber Spire", &nes_snap), ("Copper Disk", &fds_snap)] {
        select_row(&mut bench, title);
        bench.press(Key::X);
        let (top, _) = bench.screens_at_rest();
        assert!(matches!(top.body, Top::Picture(_)), "{title}");
        let links: Vec<&str> = bench.nav.store.media.shots().iter().map(|shot| shot.link.as_str()).collect();
        assert_eq!(links, [expected.as_str()], "{title}");
        bench.press(Key::B);
    }

    // Merged Arcade routes FBNeo and MAME2003/MAME2000 rows distinctly.
    choose_platform(&mut bench, "Arcade");
    assert_eq!(list(&mut bench).rows.total, 3);
    for (title, expected) in [("Harbor Run", &fb_snap), ("Pebble Circuit", &m3_snap), ("Boreal Strike", &m0_snap)] {
        select_row(&mut bench, title);
        bench.press(Key::X);
        let (top, _) = bench.screens_at_rest();
        assert!(matches!(top.body, Top::Picture(_)), "{title}");
        let links: Vec<&str> = bench.nav.store.media.shots().iter().map(|shot| shot.link.as_str()).collect();
        assert_eq!(links, [expected.as_str()], "{title}");
        bench.press(Key::B);
    }
}

#[test]
fn closing_blocks_gba_libretro_shots_and_picture_fetches() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-media-gba-closing");
    seed_extras_online(&bench);
    choose_platform(&mut bench, "GBA");
    list(&mut bench);
    assert_eq!(card(&mut bench).name(), "Cobalt Drift");

    let asked_before = bench.fake.host.sites.asked().len();
    assert!(bench.app.state.begin_closing());
    let spawns = bench.fake.lane_spawns.load(Ordering::Acquire);

    bench.press(Key::X);
    bench.screens();
    bench.screens();
    assert!(bench.nav.store.media.is_shots_stopped());
    assert!(bench.nav.store.media.shots().is_empty());
    assert!(bench.nav.store.media.shots_outcome().is_none());
    assert_eq!(bench.fake.lane_spawns.load(Ordering::Acquire), spawns);
    assert_eq!(bench.fake.host.sites.asked().len(), asked_before);
}

#[test]
fn changing_shots_request_while_lane_busy_or_closing_clears_stale_shots() {
    let mut bench = gamed("store-media-stale-shots");
    list(&mut bench);
    let make_req = |platform, key: &str, name: Option<&str>, thumb_kinds| ShotsRequest {
        platform,
        key: key.into(),
        name: name.map(Into::into),
        code4: None,
        source_table: None,
        box_url: None,
        snap_url: None,
        thumb_kinds,
    };
    let req_a = make_req(StorePlatform::ThreeDs, "0004000000010000", None, ThumbKinds::EMPTY);
    let req_b = make_req(StorePlatform::ThreeDs, "0004000000020000", None, ThumbKinds::EMPTY);
    let stale_shot =
        Shot { link: "https://example.org/stale.jpg".into(), caption: String::new(), layout: ShotLayout::Ctr };

    // Busy lane drops stale shots immediately when request changes.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.nav.store.media.follow_shots(&bench.app, Some(req_a.clone()));
    bench.nav.store.media.set_shots_outcome(req_a.clone(), Some(ShotsOutcome::Ready(vec![stale_shot.clone()])));
    assert_eq!(bench.nav.store.media.shots().len(), 1);

    bench.nav.store.media.follow_shots(&bench.app, Some(req_b.clone()));
    assert!(bench.nav.store.media.shots().is_empty());
    assert!(bench.nav.store.media.shots_outcome().is_none());
    assert!(bench.nav.store.media.is_shots_stopped());

    // Settling the cancelled req_a worker never repopulates stale shots.
    drop(held);
    bench.fake.workers.settle();
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    bench.nav.store.media.follow_shots(&bench.app, Some(req_b));
    assert!(!bench.nav.store.media.shots().iter().any(|shot| shot.link == stale_shot.link));

    // Closing clears stale shots for new requests.
    assert!(bench.app.state.begin_closing());
    let spawns = bench.fake.lane_spawns.load(Ordering::Acquire);
    let req_gba = make_req(StorePlatform::Gba, "gba-1", Some("Cobalt Drift"), ThumbKinds::parse("bts").unwrap());
    let req_ctr = make_req(StorePlatform::ThreeDs, "0004000000030000", None, ThumbKinds::EMPTY);
    for next_req in [req_ctr, req_gba] {
        bench.nav.store.media.set_shots_outcome(req_a.clone(), Some(ShotsOutcome::Ready(vec![stale_shot.clone()])));
        bench.nav.store.media.follow_shots(&bench.app, Some(next_req));
        assert!(bench.nav.store.media.shots().is_empty());
        assert!(bench.nav.store.media.shots_outcome().is_none());
        assert!(bench.nav.store.media.is_shots_stopped());
    }
    assert_eq!(bench.fake.lane_spawns.load(Ordering::Acquire), spawns);
}
