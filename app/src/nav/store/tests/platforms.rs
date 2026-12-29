//! Multi-platform Store picker, retro shelves, sorts, search, and bookmarks.

use server::homebrew::fetch::FetchError;
use server::host::{Served, Site};
use server::lock::LockExt;
use server::store::catalog::cache_fs::{LEGACY_PLAY_LATER_TXT, StoreCacheFs};
use server::store::catalog::sync::StoreSources;
use server::store::catalog::{BookmarkKey, StorePlatform};
use sha2::{Digest, Sha256};
use ui::model::controls::store::{DOWNLOAD, RETRY};
use ui::model::{Held, Key, StoreCheck, StoreItem, Tab, Touch};

use super::games::{gamed, place};
use super::kept::close;
use super::*;
use crate::tests::Fake;
use crate::tests::updates::{extras_signer, retro_signer};

const SAMPLE_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// Valid RFC 1952 gzip stream using uncompressed DEFLATE stored blocks.
pub(super) fn pack_gzip(raw: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x00, 0xff];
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
    let crc = crc32_ieee(raw);
    out.extend_from_slice(&crc.to_le_bytes());
    out.extend_from_slice(&(raw.len() as u32).to_le_bytes());
    out
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

pub(super) fn sha_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

pub(super) fn serve_file(bench: &Bench, url: &str, bytes: Vec<u8>) {
    bench.fake.host.sites.serve(url, Site::File(Served { bytes, ..Served::default() }));
}

/// Seeds signed GBA catalog, ranks, curated, and custom collections.
pub(super) fn seed_gba_online(bench: &Bench) {
    let extras_pair = extras_signer();
    let retro_pair = retro_signer();
    let sources = StoreSources::with_keys(Some(*extras_pair.pk), *retro_pair.pk);
    let extras = &sources.extras_base_url;
    let retro = &sources.retro_base_url;

    let gba_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\n\
                   gba-1\tCobalt Drift\tUSA\t2004\tHarbor Labs\t0\n\
                   gba-2\tAmber Ridge\tEUR\t2001\tQuarrix\t0\n\
                   gba-3\tLantern Echo\tJPN\t2003\tNorthlight\t0\n";
    let gba_gz = pack_gzip(gba_tsv.as_bytes());
    let retro_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\ngba\t3\t{}\t{}\t{}\n",
        sha_hex(gba_tsv.as_bytes()),
        gba_tsv.len(),
        gba_gz.len()
    );
    let retro_sig = retro_pair.sk.sign(retro_idx.as_bytes(), None);
    let ranks_idx = format!("table\trows\tsha256\tbytes\tpacked\nsnes.ranks\t1\t{}\t1\t1\n", sha_hex(b"r"));
    let ranks_sig = retro_pair.sk.sign(ranks_idx.as_bytes(), None);

    let ranks_tsv = "game_key\tpop_rank\tcritic_score\tra_players\tra_achievements\tra_points\tra_ratio_x100\tbadges_mask\n\
                     gba-1\t1\t91\t400\t48\t300\t150\t0\n\
                     gba-2\t5\t95\t220\t12\t120\t110\t0\n";
    let ranks_gz = pack_gzip(ranks_tsv.as_bytes());
    let cols_tsv = "kgb-collections\t1\n\
                    C\tgba-gems\tgba\ttop\tCobalt Gems\tHarbor Club\thttps://example.org/g\t1\n\
                    M\tgba-gems\t1\tgba-1\tEssential pick.\n";
    let cols_gz = pack_gzip(cols_tsv.as_bytes());
    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700001000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n\
         collections\tall\t{}\t{}\t{}\t1\tentries=1;packed_sha256={};path=collections.tsv.gz\n\
         ranks\tgba\t{}\t{}\t{}\t2\tpacked_sha256={};path=ranks/gba.ranks.tsv.gz\n",
        sha_hex(retro_idx.as_bytes()),
        sha_hex(cols_tsv.as_bytes()),
        cols_tsv.len(),
        cols_gz.len(),
        sha_hex(&cols_gz),
        sha_hex(ranks_tsv.as_bytes()),
        ranks_tsv.len(),
        ranks_gz.len(),
        sha_hex(&ranks_gz),
    );
    let store_sig = extras_pair.sk.sign(store_idx.as_bytes(), None);

    serve_file(bench, &format!("{extras}/store.index.tsv"), store_idx.into_bytes());
    serve_file(bench, &format!("{extras}/store.index.tsv.sig"), store_sig.as_ref().to_vec());
    serve_file(bench, &format!("{extras}/ranks/gba.ranks.tsv.gz"), ranks_gz);
    serve_file(bench, &format!("{extras}/collections.tsv.gz"), cols_gz);
    serve_file(bench, &format!("{retro}/tables/index.tsv"), retro_idx.into_bytes());
    serve_file(bench, &format!("{retro}/tables/index.tsv.sig"), retro_sig.as_ref().to_vec());
    serve_file(bench, &format!("{retro}/tables/ranks.index.tsv"), ranks_idx.into_bytes());
    serve_file(bench, &format!("{retro}/tables/ranks.index.tsv.sig"), ranks_sig.as_ref().to_vec());
    serve_file(bench, &format!("{retro}/tables/gba.tsv.gz"), gba_gz);

    let cache = StoreCacheFs::default();
    let custom_path = cache.custom_collection_path("late-night").unwrap();
    if let Some((dir, _)) = custom_path.rsplit_once('/') {
        bench.app.sd.mkdirs(dir).unwrap();
    }
    let custom = "kgb-collections\t1\n\
                  C\tuser-gba\tgba\tcustom\tLate Night GBA\tCoast Guild\thttps://example.org/u\t1\n\
                  M\tuser-gba\t1\tgba-2\tQuiet classic.\n";
    bench.app.sd.write_all(&custom_path, custom.as_bytes()).unwrap();
}

/// Collects every menu row name and value.
pub(super) fn all_menu_rows(bench: &mut Bench) -> Vec<(String, String)> {
    let total = menu(bench).rows.total;
    let mut seen = Vec::with_capacity(total);
    for _ in 0..total {
        let shown = menu(bench);
        let at = shown.rows.cursor.unwrap();
        let row = &shown.rows.rows[at];
        seen.push((row.name.clone(), row.value.clone()));
        bench.press(Key::Down);
    }
    seen
}

/// Picks a platform from Store via SELECT.
pub(super) fn choose_platform(bench: &mut Bench, name: &str) {
    bench.press(Key::Select);
    while at_cursor(bench) != name {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
}

#[test]
fn primary_and_secondary_platform_picker_keep_exact_order_and_old_3ds_hints() {
    let mut bench = Bench::old_3ds("store-platforms-old3ds", &unchecked());
    place(&bench);
    settle(&mut bench);
    bench.tap(Touch::Tab(Tab::Store));
    list(&mut bench);

    bench.press(Key::Select);
    let primary = all_menu_rows(&mut bench);
    let names: Vec<&str> = primary.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "3DS",
            "DS & DSi",
            "GBA",
            "GB",
            "GBC",
            "NES",
            "SNES",
            "MD",
            "SMS",
            "GG",
            "PCE",
            "PS1",
            "Arcade",
            "More systems…",
        ]
    );
    let hint = |name: &str| primary.iter().find(|(n, _)| n == name).unwrap().1.as_str();
    assert_eq!((hint("GBA"), hint("PS1"), hint("Arcade")), ("", "New 3DS", "New 3DS"));

    // Open More systems… and check secondary platforms and hints.
    while at_cursor(&mut bench) != "More systems…" {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
    let secondary = all_menu_rows(&mut bench);
    let sec_names: Vec<&str> = secondary.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        sec_names,
        [
            "Virtual Boy",
            "Famicom Disk",
            "Neo Geo Pocket",
            "Neo Geo Pocket Color",
            "WonderSwan",
            "WonderSwan Color",
            "Atari 2600",
            "Atari 7800",
            "Atari Lynx",
            "Sega 32X",
            "Sega CD",
            "SG-1000",
            "Nintendo 64",
        ]
    );
    let sec_hint = |name: &str| secondary.iter().find(|(n, _)| n == name).unwrap().1.as_str();
    assert_eq!((sec_hint("Virtual Boy"), sec_hint("Sega 32X"), sec_hint("Nintendo 64")), ("", "New 3DS", "New 3DS"));
}

#[test]
fn retro_autofetches_on_visit_caches_and_handles_offline_and_unpublished() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-retro-autofetch");
    seed_gba_online(&bench);
    assert!(bench.fake.host.sites.asked().is_empty());

    // Visiting uncached GBA online auto-fetches only GBA without X.
    choose_platform(&mut bench, "GBA");
    let ready = list(&mut bench);
    assert_eq!(
        (ready.title.as_str(), ready.check, ready.has_table, ready.rows.total),
        ("GBA", StoreCheck::Current, true, 3)
    );
    assert_eq!(ready.rows.rows[0].name, "Cobalt Drift");
    assert_eq!(ready.rows.rows[0].detail, "Pop #1");
    assert_eq!(ready.rows.rows[0].platform, "RA");
    let asked = bench.fake.host.sites.asked();
    assert!(asked.iter().any(|url| url.ends_with("/tables/gba.tsv.gz")));
    assert!(!asked.iter().any(|url| url.ends_with("/tables/snes.tsv.gz") || url.ends_with("/tables/nds.tsv.gz")));

    // Re-entering cached GBA reads SD cache with zero network calls.
    let asked_before = asked.len();
    choose_platform(&mut bench, "3DS");
    list(&mut bench);
    choose_platform(&mut bench, "GBA");
    let cached = list(&mut bench);
    assert_eq!((cached.check, cached.rows.total), (StoreCheck::Current, 3));
    assert_eq!(bench.fake.host.sites.asked().len(), asked_before);

    // Unpublished platform lands on NotDownloaded with bottom Download button.
    choose_platform(&mut bench, "DS & DSi");
    let ds = list(&mut bench);
    assert_eq!((ds.title.as_str(), ds.check), ("DS & DSi", StoreCheck::NotDownloaded));
    assert_eq!(ds.shelves, ["All", "Play later"]);
    assert_eq!(panel(&mut bench).actions[1].binding, DOWNLOAD);
    let top_hints = bench.screens().0.hints;
    assert!(top_hints.iter().any(|hint| hint.keys.as_ref() == [Key::A] && hint.label == "Options"), "{top_hints:?}");
    let after_unpub = bench.fake.host.sites.asked().len();
    bench.screens_at_rest();
    assert_eq!(bench.fake.host.sites.asked().len(), after_unpub);

    // Offline console visiting uncached SNES lands on Offline immediately.
    let mut offline_fake = Fake::new();
    offline_fake.host.web_error = Some(FetchError::NoNetwork);
    let mut off = Bench::on_console("store-retro-offline", &unchecked(), offline_fake);
    settle(&mut off);
    off.tap(Touch::Tab(Tab::Store));
    list(&mut off);
    choose_platform(&mut off, "SNES");
    assert_eq!(list(&mut off).check, StoreCheck::Offline);
    assert_eq!(panel(&mut off).actions[1].binding, RETRY);
    let off_hints = off.screens().0.hints;
    assert!(off_hints.iter().any(|hint| hint.keys.as_ref() == [Key::A] && hint.label == "Options"), "{off_hints:?}");
    let after_off = off.fake.host.sites.asked().len();
    off.screens_at_rest();
    assert_eq!(off.fake.host.sites.asked().len(), after_off);
}

#[test]
fn discovery_shelves_sorts_live_search_and_collection_attribution() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-retro-discovery");
    seed_gba_online(&bench);
    choose_platform(&mut bench, "GBA");
    let ready = list(&mut bench);
    assert_eq!(
        ready.shelves,
        ["All", "Most Popular", "Top Rated", "RetroAchievements", "Cobalt Gems", "Late Night GBA", "Play later"]
    );

    // Switch to Cobalt Gems and check card and Details.
    let col_idx = ready.shelves.iter().position(|name| name == "Cobalt Gems").unwrap();
    bench.tap(Touch::Filter(col_idx));
    let on_col = list(&mut bench);
    assert_eq!((on_col.shelf_at, on_col.rows.total), (col_idx, 1));
    let StoreItem::Game(card_game) = card(&mut bench) else { panic!("expected game card") };
    assert_eq!((card_game.rating.as_str(), card_game.collection.as_str()), ("9.1", "Cobalt Gems"));

    let info = details(&mut bench);
    assert_eq!(value(&info, "Popularity"), Some("Pop #1"));
    assert_eq!(value(&info, "Rating"), Some("9.1"));
    assert_eq!(value(&info, "Cobalt Gems"), Some("#1 · Essential pick."));

    // Test Rating, Achievements, Year, and Order sorts.
    bench.tap(Touch::Filter(0));
    view(&mut bench, "Rating");
    let rated = list(&mut bench);
    assert_eq!(
        (rated.summary.as_str(), rated.rows.rows[0].name.as_str(), rated.rows.rows[0].is_starred),
        ("Rating ↓", "Amber Ridge", true)
    );
    view(&mut bench, "Achievements");
    assert_eq!(list(&mut bench).rows.rows[0].name, "Cobalt Drift");
    view(&mut bench, "Year");
    assert_eq!(
        (list(&mut bench).summary.as_str(), list(&mut bench).rows.rows[0].name.as_str()),
        ("Year ↓", "Cobalt Drift")
    );
    view(&mut bench, "Order");
    assert_eq!(
        (list(&mut bench).summary.as_str(), list(&mut bench).rows.rows[0].name.as_str()),
        ("Year ↑", "Amber Ridge")
    );

    // Case-folded live search narrows results and Clear search restores them.
    search(&mut bench, "lantern");
    let found = list(&mut bench);
    assert_eq!((found.rows.total, found.rows.rows[0].name.as_str()), (1, "Lantern Echo"));
    bench.press(Key::B);
    assert_eq!(list(&mut bench).rows.total, 3);
}

#[test]
fn cross_platform_play_later_bookmarks_persist_and_migrate_legacy() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-retro-bookmarks");
    bench.app.sd.write_all(LEGACY_PLAY_LATER_TXT, b"0004000000055D00\n").unwrap();
    seed_gba_online(&bench);
    choose_platform(&mut bench, "GBA");
    list(&mut bench);

    // Bookmark Cobalt Drift on GBA.
    option(&mut bench, "Add to Play later");
    let after = list(&mut bench);
    assert_eq!(after.rows.rows[0].standing, Standing::Listed);

    // Play later shelf on GBA shows only Cobalt Drift.
    let later_idx = after.shelves.len() - 1;
    bench.tap(Touch::Filter(later_idx));
    let on_later = list(&mut bench);
    assert_eq!((on_later.rows.total, on_later.rows.rows[0].name.as_str()), (1, "Cobalt Drift"));

    // Verify bookmarks.txt holds migrated 3DS and new GBA entries.
    view(&mut bench, "Rating");
    let sd = close(bench);
    let cache = StoreCacheFs::default();
    let kept = cache.load_bookmarks(sd.as_ref(), None).unwrap();
    assert!(kept.contains(&BookmarkKey::for_platform(StorePlatform::ThreeDs, "0004000000055d00").unwrap()));
    assert!(kept.contains(&BookmarkKey::for_platform(StorePlatform::Gba, "gba-1").unwrap()));

    // Restart restores GBA platform, Rating sort, and bookmark.
    let mut reopened = Bench::on(sd);
    settle(&mut reopened);
    reopened.tap(Touch::Tab(Tab::Store));
    let shown = list(&mut reopened);
    assert_eq!((shown.title.as_str(), shown.summary.as_str()), ("GBA", "Rating ↓"));
    assert!(shown.rows.rows.iter().any(|row| row.name == "Cobalt Drift" && row.standing == Standing::Listed));
}

#[test]
fn retro_panel_top_hints_render_without_dropping_with_and_without_search() {
    use ui::Canvas;
    use ui::canvas::record::{self, Loss};
    use ui::model::TopScreen;
    use ui::palette::{Theme, ThemePalette};
    use ui::screens::{TOP, draw_top};

    let _serial = RETRO_TURN_TEST.locked();
    let assert_hints_drawn = |screen: &TopScreen, want: &[&str]| {
        for theme in [Theme::Dark, Theme::Light] {
            let mut canvas = Canvas::new(TOP.0, TOP.1);
            canvas.set_palette(theme.palette());
            record::start();
            draw_top(&mut canvas, screen);
            let (clips, drawn) = record::finish_with_texts();
            let words: Vec<&str> = drawn.iter().map(|item| item.text.as_str()).collect();
            for label in want {
                assert!(words.contains(label), "{theme:?}: missing {label:?} in {words:?}");
            }
            let dropped: Vec<&str> =
                clips.iter().filter(|clip| clip.loss == Loss::Dropped).map(|clip| clip.whole.as_str()).collect();
            assert!(dropped.is_empty(), "{theme:?}: dropped hints {dropped:?}");
        }
    };

    // Unpublished retro keeps A Options and lights Key::A.
    let mut bench = gamed("store-retro-hints-unpub");
    seed_gba_online(&bench);
    choose_platform(&mut bench, "DS & DSi");
    assert_eq!(list(&mut bench).check, StoreCheck::NotDownloaded);
    let screens = bench.screens();
    let labels: Vec<&str> = screens.0.hints.iter().map(|hint| hint.label.as_ref()).collect();
    assert_eq!(labels, ["Options", "Platform"]);
    assert_hints_drawn(&screens.0, &["Options", "Platform", "Tabs"]);
    assert_eq!(crate::nav::light(Some(Held::Key(Key::A)), screens).1.held, Some(Held::Key(Key::A)));

    search(&mut bench, "cobalt");
    let searched_top = bench.screens().0;
    let searched_labels: Vec<&str> = searched_top.hints.iter().map(|hint| hint.label.as_ref()).collect();
    assert_eq!(searched_labels, ["Options", "Clear search"]);
    assert_hints_drawn(&searched_top, &["Options", "Clear search", "Tabs"]);

    // Offline retro keeps A Options and lights Key::A.
    let mut offline_fake = Fake::new();
    offline_fake.host.web_error = Some(FetchError::NoNetwork);
    let mut off = Bench::on_console("store-retro-hints-offline", &unchecked(), offline_fake);
    settle(&mut off);
    off.tap(Touch::Tab(Tab::Store));
    list(&mut off);
    choose_platform(&mut off, "SNES");
    assert_eq!(list(&mut off).check, StoreCheck::Offline);
    let off_screens = off.screens();
    let off_labels: Vec<&str> = off_screens.0.hints.iter().map(|hint| hint.label.as_ref()).collect();
    assert_eq!(off_labels, ["Options", "Platform"]);
    assert_hints_drawn(&off_screens.0, &["Options", "Platform", "Tabs"]);
    assert_eq!(crate::nav::light(Some(Held::Key(Key::A)), off_screens).1.held, Some(Held::Key(Key::A)));

    search(&mut off, "ridge");
    let off_search = off.screens().0;
    let off_search_labels: Vec<&str> = off_search.hints.iter().map(|hint| hint.label.as_ref()).collect();
    assert_eq!(off_search_labels, ["Options", "Clear search"]);
    assert_hints_drawn(&off_search, &["Options", "Clear search", "Tabs"]);

    // Failed retro keeps A Options and lights Key::A.
    let mut failed = gamed("store-retro-hints-failed");
    let retro_url = format!("{}/tables/index.tsv", StoreSources::production().retro_base_url);
    failed.fake.host.sites.serve(&retro_url, Site::File(Served { busy: usize::MAX, ..Served::default() }));
    choose_platform(&mut failed, "SNES");
    assert_eq!(list(&mut failed).check, StoreCheck::Failed);
    let fail_screens = failed.screens();
    let fail_labels: Vec<&str> = fail_screens.0.hints.iter().map(|hint| hint.label.as_ref()).collect();
    assert_eq!(fail_labels, ["Options", "Platform"]);
    assert_hints_drawn(&fail_screens.0, &["Options", "Platform", "Tabs"]);
    assert_eq!(crate::nav::light(Some(Held::Key(Key::A)), fail_screens).1.held, Some(Held::Key(Key::A)));
}
