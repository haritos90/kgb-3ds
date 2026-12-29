//! On-demand Details descriptions and dual-screen 3DS/DS Store screenshots.

use std::fmt::Write as _;
use std::io::Write as _;

use server::lock::LockExt;
use server::store::catalog::sync::StoreSources;
use server::store::catalog::sync::loader::ShotsOutcome;
use server::store::catalog::{StorePlatform, ThumbKinds, resolve_desc_shard};
use server::store::details::{Shot, ShotLayout};
use server::store::extras::shard::{SHARD_COUNT, shard_bucket};
use ui::Label;
use ui::model::controls::store::SHOTS;
use ui::model::{Bottom, FactRow, Key, Tab, Top, Touch};
use ui::palette::MATTE;
use ui::picture::Picture;
use ui::screens::TOP;
use ui::{Canvas, bmp};

use super::games::{AMBER, gamed};
use super::kept::close;
use super::platforms::{choose_platform, pack_gzip, serve_file, sha_hex};
use super::*;
use crate::language;
use crate::nav::store::media::ShotsRequest;
use crate::tests::updates::{extras_signer, retro_signer};

const SAMPLE_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const SKY: u32 = 0x3070C0;
const GRASS: u32 = 0x40A040;
const SUN: u32 = 0xE0A020;

/// Valid RFC 1950 zlib stream using uncompressed DEFLATE stored blocks.
fn pack_zlib(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut rest = raw;
    loop {
        let take = rest.len().min(u16::MAX as usize);
        let is_last = take == rest.len();
        out.push(u8::from(is_last));
        let len = take as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(&rest[..take]);
        rest = &rest[take..];
        if is_last {
            break;
        }
    }
    let adler = adler32(raw);
    out.extend_from_slice(&adler.to_be_bytes());
    out
}

fn adler32(bytes: &[u8]) -> u32 {
    const MOD: u32 = 65_521;
    let (mut s1, mut s2) = (1u32, 0u32);
    for &byte in bytes {
        s1 = (s1 + u32::from(byte)) % MOD;
        s2 = (s2 + s1) % MOD;
    }
    (s2 << 16) | s1
}

fn pack_rgb(color: u32) -> u16 {
    let (red, green, blue) = ((color >> 16) & 0xFF, (color >> 8) & 0xFF, color & 0xFF);
    ((red >> 3) << 11 | (green >> 2) << 5 | blue >> 3) as u16
}

fn solid(width: usize, height: usize, color: u32) -> Picture {
    Picture::from_pixels(width, height, vec![pack_rgb(color); width * height]).unwrap()
}

fn noisy_ctr() -> Picture {
    let (mut top, mut bottom) = (Canvas::new(TOP.0, TOP.1), Canvas::new(320, 240));
    top.clear(SKY);
    bottom.clear(GRASS);
    let mut pixels = Picture::from_screens(&top, &bottom, MATTE).unwrap().pixels().to_vec();
    pixels[400 * 300 + 10] = pack_rgb(SUN);
    Picture::from_pixels(400, 480, pixels).unwrap()
}

fn bmp_bytes(picture: &Picture) -> Vec<u8> {
    let mut file = Vec::new();
    bmp::write(picture, |row| file.write_all(row)).unwrap();
    file
}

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

fn build_manifest(platform: &str, bucket: u8, raw_len: usize, packed: &[u8]) -> (String, Vec<u8>) {
    let empty_raw = format!("kgb-desc\t1\t{platform}\n");
    let empty_z = pack_zlib(empty_raw.as_bytes());
    let mut manifest = String::from("shard\traw_bytes\tz_bytes\tkeys\ttexts\tsha256\n");
    for idx in 0..SHARD_COUNT {
        if idx == usize::from(bucket) {
            writeln!(manifest, "{idx:02x}\t{raw_len}\t{}\t1\t1\t{}", packed.len(), sha_hex(packed)).unwrap();
        } else {
            writeln!(manifest, "{idx:02x}\t{}\t{}\t0\t0\t{}", empty_raw.len(), empty_z.len(), sha_hex(&empty_z))
                .unwrap();
        }
    }
    (manifest, empty_z)
}

fn is_shard_url(url: &str) -> bool {
    std::path::Path::new(url).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("z"))
}

fn seed_desc_platform(
    bench: &Bench,
    extras: &str,
    plat: &str,
    bucket: u8,
    filename: &str,
    raw: &str,
    shots: u8,
) -> String {
    let packed = pack_zlib(raw.as_bytes());
    let (manifest, _) = build_manifest(plat, bucket, raw.len(), &packed);
    let line = format!(
        "desc\t{plat}\t{}\t{}\t{}\t1\tshards=256;max_raw=4096;max_z=4096;with_desc=1;with_shots={shots}\n",
        sha_hex(manifest.as_bytes()),
        raw.len(),
        packed.len(),
    );
    serve_file(bench, &format!("{extras}/desc/{plat}/manifest.tsv"), manifest.into_bytes());
    serve_file(bench, &format!("{extras}/desc/{plat}/{filename}"), packed);
    line
}

/// Seeds signed index with descriptions, NDS+DSi tables, and dual-screen shots.
pub(super) fn seed_extras_online(bench: &Bench) -> (String, String) {
    let extras_pair = extras_signer();
    let retro_pair = retro_signer();
    let sources = StoreSources::with_keys(Some(*extras_pair.pk), *retro_pair.pk);
    let extras = &sources.extras_base_url;
    let retro = &sources.retro_base_url;

    // Real 3ds, nds and dsi shards use stem buckets.
    let ctr_hex = server::title_id::hex(AMBER[1]).to_string();
    let ctr_target = resolve_desc_shard(StorePlatform::ThreeDs, &ctr_hex, Some("CTR-P-AAAE"), None).unwrap();
    assert_eq!((ctr_target.bucket, ctr_target.lookup_key.as_str()), (shard_bucket("AAA"), ctr_hex.as_str()));
    let ctr_raw = format!(
        "kgb-desc\t1\t3ds\nI\t{ctr_hex}\t0\t\t\t\nT\t0\t3dsdb\ten\tSunlit trails wind across the amber cliffs.\n"
    );
    let nds_target = resolve_desc_shard(StorePlatform::DsAndDsi, "A2DE", None, None).unwrap();
    let nds_raw = "kgb-desc\t1\tnds\nI\tA2DE\t0\t\t\t\nT\t0\tgametdb\ten\tChrono portals gleam over frozen towers.\n";
    let dsi_target = resolve_desc_shard(StorePlatform::DsAndDsi, "KCRV", None, None).unwrap();
    let dsi_raw = "kgb-desc\t1\tdsi\nI\tKCRV\t0\tdsiware\t1\t000480044B435256\nT\t0\tgametdb\ten\tTurbo racers hug the cobalt ridge.\n";
    let gba_target = resolve_desc_shard(StorePlatform::Gba, "gba-1", None, None).unwrap();
    let gba_raw =
        "kgb-desc\t1\tgba\nI\tgba-1\t0\t\t\t\nT\t0\tlibretro\ten\tGlide past coral shoals in a brisk voyage.\n";

    let mut desc_lines = String::new();
    for (plat, target, raw, shots) in [
        ("3ds", &ctr_target, ctr_raw.as_str(), 0),
        ("dsi", &dsi_target, dsi_raw, 1),
        ("gba", &gba_target, gba_raw, 0),
        ("nds", &nds_target, nds_raw, 0),
    ] {
        desc_lines.push_str(&seed_desc_platform(bench, extras, plat, target.bucket, &target.filename, raw, shots));
    }

    let nds_tsv = "key\tname\tregion\tyear\tpublisher\tcode\tis_hack\tkinds\n\
                   nds-1\tStarlight Chrono\tUSA\t2008\tBoreal Works\tA2DE\t0\tbts\n";
    let nds_gz = pack_gzip(nds_tsv.as_bytes());
    let gba_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\tkinds\n\
                   gba-1\tCobalt Drift\tUSA\t2004\tHarbor Labs\t0\tbts\n";
    let gba_gz = pack_gzip(gba_tsv.as_bytes());
    let dsi_tsv = "key\tname\tregion\tyear\tpublisher\tcode\tis_hack\tkinds\n\
                   dsi-1\tCobalt Rally\tUSA\t2010\tNorthlight\tKCRV\t0\ts\n";
    let dsi_gz = pack_gzip(dsi_tsv.as_bytes());
    let retro_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\ndsi\t1\t{}\t{}\t{}\ngba\t1\t{}\t{}\t{}\nnds\t1\t{}\t{}\t{}\n",
        sha_hex(dsi_tsv.as_bytes()),
        dsi_tsv.len(),
        dsi_gz.len(),
        sha_hex(gba_tsv.as_bytes()),
        gba_tsv.len(),
        gba_gz.len(),
        sha_hex(nds_tsv.as_bytes()),
        nds_tsv.len(),
        nds_gz.len(),
    );
    let retro_sig = retro_pair.sk.sign(retro_idx.as_bytes(), None);

    let shots_3ds = format!("title\tfolder\tcount\n{ctr_hex}\tbase\t1\n");
    let shots_3ds_gz = pack_gzip(shots_3ds.as_bytes());
    let shots_dsi = "code\tfolder\tcount\ttitle\nKCRV\tdsiware\t1\t000480044B435256\n";
    let shots_dsi_gz = pack_gzip(shots_dsi.as_bytes());

    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700002000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n\
         {desc_lines}\
         shots\t3ds\t{}\t{}\t{}\t1\tpacked_sha256={};path=shots/3ds.shots.tsv.gz\n\
         shots\tdsi\t{}\t{}\t{}\t1\tpacked_sha256={};path=shots/dsi.shots.tsv.gz\n",
        sha_hex(retro_idx.as_bytes()),
        sha_hex(shots_3ds.as_bytes()),
        shots_3ds.len(),
        shots_3ds_gz.len(),
        sha_hex(&shots_3ds_gz),
        sha_hex(shots_dsi.as_bytes()),
        shots_dsi.len(),
        shots_dsi_gz.len(),
        sha_hex(&shots_dsi_gz),
    );
    let store_sig = extras_pair.sk.sign(store_idx.as_bytes(), None);

    serve_file(bench, &format!("{extras}/store.index.tsv"), store_idx.into_bytes());
    serve_file(bench, &format!("{extras}/store.index.tsv.sig"), store_sig.as_ref().to_vec());
    serve_file(bench, &format!("{extras}/shots/3ds.shots.tsv.gz"), shots_3ds_gz);
    serve_file(bench, &format!("{extras}/shots/dsi.shots.tsv.gz"), shots_dsi_gz);
    serve_file(bench, &format!("{retro}/tables/index.tsv"), retro_idx.into_bytes());
    serve_file(bench, &format!("{retro}/tables/index.tsv.sig"), retro_sig.as_ref().to_vec());
    serve_file(bench, &format!("{retro}/tables/dsi.tsv.gz"), dsi_gz);
    serve_file(bench, &format!("{retro}/tables/gba.tsv.gz"), gba_gz);
    serve_file(bench, &format!("{retro}/tables/nds.tsv.gz"), nds_gz);

    let ctr_url = format!(
        "https://raw.githubusercontent.com/ghost-land/3dsdb/{SAMPLE_COMMIT}/db/3ds/base/{ctr_hex}/screenshots/screenshot_1.jpg"
    );
    let dsi_url = format!(
        "https://raw.githubusercontent.com/ghost-land/3dsdb/{SAMPLE_COMMIT}/db/3ds/dsiware/000480044B435256/screenshots/screenshot_1.jpg"
    );
    (ctr_url, dsi_url)
}

/// Collects Details lines after on-demand loads finish.
pub(super) fn detail_lines(bench: &mut Bench) -> Vec<String> {
    option(bench, "Details");
    bench.screens_at_rest();
    let found = rows(bench);
    leave(bench);
    found
        .into_iter()
        .filter_map(|row| match row {
            FactRow::Line(line) => Some(line),
            _ => None,
        })
        .collect()
}

#[test]
fn browsing_preloads_no_descriptions_and_details_uses_on_demand_sd_cache() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-media-desc");
    seed_extras_online(&bench);

    // Browsing rows and opening Options never fetches description shards.
    list(&mut bench);
    bench.press(Key::Down);
    bench.press(Key::Up);
    bench.press(Key::A);
    bench.screens_at_rest();
    bench.press(Key::B);
    assert!(!bench.fake.host.sites.asked().iter().any(|url| url.contains("/desc/")));

    // Details on Amber Hollow fetches exactly one 3ds shard.
    let joined = detail_lines(&mut bench).join(" ");
    assert!(joined.contains("Sunlit trails wind across the amber cliffs."), "{joined}");
    let ctr_shards: Vec<_> = bench
        .fake
        .host
        .sites
        .asked()
        .into_iter()
        .filter(|url| url.contains("/desc/3ds/") && is_shard_url(url))
        .collect();
    assert_eq!(ctr_shards.len(), 1, "{ctr_shards:?}");

    // Restart hits SD LRU with zero /desc/ fetches.
    let sd = close(bench);
    let mut reopened = Bench::on(sd);
    settle(&mut reopened);
    reopened.tap(Touch::Tab(Tab::Store));
    list(&mut reopened);
    let cached = detail_lines(&mut reopened).join(" ");
    assert!(cached.contains("Sunlit trails wind across the amber cliffs."), "{cached}");
    assert!(!reopened.fake.host.sites.asked().iter().any(|url| url.contains("/desc/")));

    // Retro GBA, NDS and DSi games load descriptions on demand.
    seed_extras_online(&reopened);
    choose_platform(&mut reopened, "GBA");
    list(&mut reopened);
    assert!(!reopened.fake.host.sites.asked().iter().any(|url| url.contains("/desc/gba/")));
    while card(&mut reopened).name() != "Cobalt Drift" {
        reopened.press(Key::Down);
    }
    let gba_desc = detail_lines(&mut reopened).join(" ");
    assert!(gba_desc.contains("Glide past coral shoals in a brisk voyage."), "{gba_desc}");

    choose_platform(&mut reopened, "DS & DSi");
    list(&mut reopened);
    while card(&mut reopened).name() != "Starlight Chrono" {
        reopened.press(Key::Down);
    }
    let nds_desc = detail_lines(&mut reopened).join(" ");
    assert!(nds_desc.contains("Chrono portals gleam over frozen towers."), "{nds_desc}");
    while card(&mut reopened).name() != "Cobalt Rally" {
        reopened.press(Key::Down);
    }
    let dsi_desc = detail_lines(&mut reopened).join(" ");
    assert!(dsi_desc.contains("Turbo racers hug the cobalt ridge."), "{dsi_desc}");
    let ds_shards: Vec<_> = reopened
        .fake
        .host
        .sites
        .asked()
        .into_iter()
        .filter(|url| (url.contains("/desc/nds/") || url.contains("/desc/dsi/")) && is_shard_url(url))
        .collect();
    assert_eq!(ds_shards.len(), 2, "{ds_shards:?}");
}

#[test]
fn x_opens_dual_screen_3ds_and_dsi_screenshots_on_both_screens() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-media-shots");
    let (ctr_url, dsi_url) = seed_extras_online(&bench);
    bench.fake.serve(vec![(ctr_url, bmp_bytes(&noisy_ctr())), (dsi_url, bmp_bytes(&solid(256, 384, SKY)))]);

    let card_panel = panel(&mut bench);
    assert_eq!((card_panel.actions[1].binding, card_panel.actions[1].is_enabled), (SHOTS, true));

    // X splits the 400x480 3DS shot across both screens.
    bench.press(Key::X);
    let (top, bottom) = bench.screens_at_rest();
    assert!(matches!((&top.body, &bottom.body), (Top::Picture(_), Bottom::Shot(_))));

    // Y toggles single-screen view; B returns to Store.
    bench.press(Key::Y);
    assert!(matches!(bench.screens().1.body, Bottom::Picture(_)));
    bench.press(Key::B);
    assert!(matches!(bench.screens().1.body, Bottom::StorePanel(_)));

    // Auto-fetch NDS+DSi retro tables and check ShotLayout::Ds split.
    choose_platform(&mut bench, "DS & DSi");
    let ds = list(&mut bench);
    assert_eq!(ds.rows.total, 2);
    assert!(ds.rows.rows.iter().any(|row| row.name == "Starlight Chrono"));
    while card(&mut bench).name() != "Cobalt Rally" {
        bench.press(Key::Down);
    }

    bench.press(Key::X);
    let (top, bottom) = bench.screens_at_rest();
    assert!(matches!((&top.body, &bottom.body), (Top::Picture(_), Bottom::Shot(_))));
}

#[test]
fn closing_blocks_on_demand_desc_and_shots_workers() {
    let mut bench = gamed("store-media-closing");
    seed_extras_online(&bench);
    list(&mut bench);
    assert!(bench.app.state.begin_closing());
    let spawns = bench.fake.lane_spawns.load(Ordering::Acquire);
    option(&mut bench, "Details");
    bench.screens();
    assert!(bench.nav.store.media.is_desc_stopped());
    assert_eq!(bench.fake.lane_spawns.load(Ordering::Acquire), spawns);
    leave(&mut bench);
    bench.press(Key::X);
    bench.screens();
    assert!(bench.nav.store.media.is_shots_stopped());
    assert_eq!(bench.fake.lane_spawns.load(Ordering::Acquire), spawns);
    assert!(bench.fake.host.sites.asked().is_empty());
}

#[test]
fn why_no_game_shot_shows_loading_until_image_downloads() {
    let mut bench = gamed("store-media-why-shot");
    list(&mut bench);
    let req = ShotsRequest {
        platform: StorePlatform::ThreeDs,
        key: "00040000000FC500".into(),
        name: None,
        code4: None,
        box_url: None,
        snap_url: None,
        thumb_kinds: ThumbKinds::EMPTY,
    };
    let sample_shot =
        Shot { link: "https://example.org/screenshot_1.jpg".into(), caption: String::new(), layout: ShotLayout::Ctr };

    // Unresolved outcome shows Loading.
    bench.nav.store.media.set_shots_outcome(req.clone(), None);
    assert_eq!(bench.nav.store.why_no_game_shot(), language::string(Label::EmptyLoading));

    // Non-empty Ready list shows Loading while image downloads.
    bench.nav.store.media.set_shots_outcome(req.clone(), Some(ShotsOutcome::Ready(vec![sample_shot])));
    assert_eq!(bench.nav.store.why_no_game_shot(), language::string(Label::EmptyLoading));

    // Offline shows offline prompt; empty Ready or Failed shows no-shots.
    bench.nav.store.media.set_shots_outcome(req.clone(), Some(ShotsOutcome::Offline));
    assert_eq!(bench.nav.store.why_no_game_shot(), language::string(Label::EmptyStoreOffline));
    bench.nav.store.media.set_shots_outcome(req.clone(), Some(ShotsOutcome::Ready(Vec::new())));
    assert_eq!(bench.nav.store.why_no_game_shot(), language::string(Label::EmptyGameNoShots));
    bench.nav.store.media.set_shots_outcome(req, Some(ShotsOutcome::Failed));
    assert_eq!(bench.nav.store.why_no_game_shot(), language::string(Label::EmptyGameNoShots));

    // Pressing X keeps Loading notice until picture finishes downloading.
    let (ctr_url, _) = seed_extras_online(&bench);
    bench.fake.serve(vec![(ctr_url, bmp_bytes(&noisy_ctr()))]);
    bench.nav.store.media.cancel();
    bench.press(Key::X);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.screens();
    // Release shot URL resolver while holding picture fetch.
    drop(held);
    bench.fake.workers.settle();
    let held_pic = bench.fake.lane_pause.hold();
    let (top, _) = bench.screens();
    let Top::Notice(notice) = top.body else { panic!("expected Loading notice before picture decode") };
    assert_eq!(notice.lines[0].text, language::string(Label::EmptyLoading));
    drop(held_pic);
    bench.fake.workers.settle();
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    let (top, bottom) = bench.screens_at_rest();
    assert!(matches!((&top.body, &bottom.body), (Top::Picture(_), Bottom::Shot(_))));
}

#[test]
fn retro_games_resolve_libretro_png_shots_for_gba_nds_and_dsi() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-media-libretro");
    let (_, dsi_url) = seed_extras_online(&bench);
    let base = "https://raw.githubusercontent.com/libretro-thumbnails";
    let lib = |repo, dir, name| format!("{base}/{repo}/master/{dir}/{name}.png");
    let folders = ["Named_Snaps", "Named_Titles", "Named_Boxarts"];
    let gba = folders.map(|dir| lib("Nintendo_-_Game_Boy_Advance", dir, "Cobalt%20Drift"));
    let nds = folders.map(|dir| lib("Nintendo_-_Nintendo_DS", dir, "Starlight%20Chrono"));
    let dsi_snap = lib("Nintendo_-_Nintendo_DSi", "Named_Snaps", "Cobalt%20Rally");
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
    while card(&mut bench).name() != "Starlight Chrono" {
        bench.press(Key::Down);
    }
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
    while card(&mut bench).name() != "Cobalt Rally" {
        bench.press(Key::Down);
    }
    bench.press(Key::X);
    assert_eq!(shown(&mut bench), Some(true));
    let dsi = bench.nav.store.media.shots();
    assert_eq!((dsi.len(), dsi[1].link.as_str(), dsi[1].layout), (2, dsi_snap.as_str(), ShotLayout::Ds));
}
