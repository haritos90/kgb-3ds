//! Store index refresh tests for active retro platforms.

use std::sync::atomic::Ordering;
use std::time::Instant;

use server::config::Check;
use server::homebrew::fetch::FetchError;
use server::host::{Served, Site};
use server::lock::LockExt;
use server::state::Checks;
use server::store::catalog::sync::StoreSources;
use ui::model::{StoreCheck, Tab, Touch};

use super::games::gamed;
use super::platforms::{choose_platform, pack_gzip, serve_file, sha_hex};
use super::*;
use crate::nav::store::{platforms, retro};
use crate::tests::Fake;
use crate::tests::updates::{OWN, extras_signer, game_row, games_signer, games_site, retro_signer};

const SAMPLE_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
const SAMPLE_TITLE: u64 = 0x0004_0000_0012_3400;

fn seed_retro_v1(bench: &Bench) {
    let extras_pair = extras_signer();
    let retro_pair = retro_signer();
    let sources = StoreSources::with_keys(Some(*extras_pair.pk), *retro_pair.pk);
    let (extras, retro) = (&sources.extras_base_url, &sources.retro_base_url);

    let gba_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\n\
                   gba-1\tAmber Ridge\tUSA\t2001\tHarbor\t0\n\
                   gba-2\tZorbel Run\tUSA\t2003\tHarbor\t0\n";
    let snes_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\nsnes-1\tBoreal Echo\tUSA\t1994\tHarbor\t0\n";
    let gba_gz = pack_gzip(gba_tsv.as_bytes());
    let snes_gz = pack_gzip(snes_tsv.as_bytes());
    let retro_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\n\
         gba\t2\t{}\t{}\t{}\n\
         snes\t1\t{}\t{}\t{}\n",
        sha_hex(gba_tsv.as_bytes()),
        gba_tsv.len(),
        gba_gz.len(),
        sha_hex(snes_tsv.as_bytes()),
        snes_tsv.len(),
        snes_gz.len(),
    );
    let retro_sig = retro_pair.sk.sign(retro_idx.as_bytes(), None).as_ref().to_vec();
    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700010000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n",
        sha_hex(retro_idx.as_bytes()),
    );
    let store_sig = extras_pair.sk.sign(store_idx.as_bytes(), None).as_ref().to_vec();

    serve_file(bench, &format!("{extras}/store.index.tsv"), store_idx.into_bytes());
    serve_file(bench, &format!("{extras}/store.index.tsv.sig"), store_sig);
    serve_file(bench, &format!("{retro}/tables/index.tsv"), retro_idx.into_bytes());
    serve_file(bench, &format!("{retro}/tables/index.tsv.sig"), retro_sig);
    serve_file(bench, &format!("{retro}/tables/gba.tsv.gz"), gba_gz);
    serve_file(bench, &format!("{retro}/tables/snes.tsv.gz"), snes_gz);
}

fn seed_retro_v2_with_ranks_and_collection(bench: &Bench) {
    let extras_pair = extras_signer();
    let retro_pair = retro_signer();
    let sources = StoreSources::with_keys(Some(*extras_pair.pk), *retro_pair.pk);
    let (extras, retro) = (&sources.extras_base_url, &sources.retro_base_url);

    let gba_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\n\
                   gba-1\tAmber Ridge\tUSA\t2001\tHarbor\t0\n\
                   gba-2\tZorbel Run\tUSA\t2003\tHarbor\t0\n\
                   gba-3\tCobalt Drift\tUSA\t2004\tHarbor\t0\n";
    let snes_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\nsnes-1\tBoreal Echo\tUSA\t1994\tHarbor\t0\n";
    let gba_gz = pack_gzip(gba_tsv.as_bytes());
    let snes_gz = pack_gzip(snes_tsv.as_bytes());
    let retro_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\n\
         gba\t3\t{}\t{}\t{}\n\
         snes\t1\t{}\t{}\t{}\n",
        sha_hex(gba_tsv.as_bytes()),
        gba_tsv.len(),
        gba_gz.len(),
        sha_hex(snes_tsv.as_bytes()),
        snes_tsv.len(),
        snes_gz.len(),
    );
    let retro_sig = retro_pair.sk.sign(retro_idx.as_bytes(), None).as_ref().to_vec();

    let retro_ranks = "key\tra_game_id\tplayers\tachievements\tpoints\ttrue_ratio\thardcore_players\n\
                       gba-2\t502\t\t50\t900\t\t\n";
    let retro_ranks_gz = pack_gzip(retro_ranks.as_bytes());
    let ranks_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\ngba.ranks\t1\t{}\t{}\t{}\n",
        sha_hex(retro_ranks.as_bytes()),
        retro_ranks.len(),
        retro_ranks_gz.len(),
    );
    let ranks_sig = retro_pair.sk.sign(ranks_idx.as_bytes(), None).as_ref().to_vec();

    let cols_tsv = "kgb-collections\t1\n\
                    C\tgba-gems\tgba\ttop\tCobalt Gems\tHarbor Club\thttps://example.org/g\t1\n\
                    M\tgba-gems\t1\tgba-3\tFresh pick.\n";
    let cols_gz = pack_gzip(cols_tsv.as_bytes());
    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700010500\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n\
         collections\tall\t{}\t{}\t{}\t1\tentries=1;packed_sha256={};path=collections.tsv.gz\n",
        sha_hex(retro_idx.as_bytes()),
        sha_hex(cols_tsv.as_bytes()),
        cols_tsv.len(),
        cols_gz.len(),
        sha_hex(&cols_gz),
    );
    let store_sig = extras_pair.sk.sign(store_idx.as_bytes(), None).as_ref().to_vec();

    serve_file(bench, &format!("{extras}/store.index.tsv"), store_idx.into_bytes());
    serve_file(bench, &format!("{extras}/store.index.tsv.sig"), store_sig);
    serve_file(bench, &format!("{extras}/collections.tsv.gz"), cols_gz);
    serve_file(bench, &format!("{retro}/tables/index.tsv"), retro_idx.into_bytes());
    serve_file(bench, &format!("{retro}/tables/index.tsv.sig"), retro_sig);
    serve_file(bench, &format!("{retro}/tables/ranks.index.tsv"), ranks_idx.into_bytes());
    serve_file(bench, &format!("{retro}/tables/ranks.index.tsv.sig"), ranks_sig);
    serve_file(bench, &format!("{retro}/tables/gba.tsv.gz"), gba_gz);
    serve_file(bench, &format!("{retro}/tables/gba.ranks.tsv.gz"), retro_ranks_gz);
    serve_file(bench, &format!("{retro}/tables/snes.tsv.gz"), snes_gz);
}

#[test]
fn games_check_refresh_updates_active_retro_platform_only() {
    let _serial = RETRO_TURN_TEST.locked();
    let served = games_site(&game_row("Zorbel Fennick", SAMPLE_TITLE, "Brindle Works"), &games_signer());
    let mut bench = Bench::on_console("store-retro-refresh", &unchecked(), Fake::installed(OWN, served));
    seed_retro_v1(&bench);
    settle(&mut bench);
    bench.tap(Touch::Tab(Tab::Store));
    list(&mut bench);

    // Initial GBA load has two unranked games.
    choose_platform(&mut bench, "GBA");
    let v1 = list(&mut bench);
    assert_eq!((v1.check, v1.rows.total), (StoreCheck::Current, 2));
    assert_eq!(v1.rows.rows[0].name, "Amber Ridge");
    assert_eq!(v1.shelves, ["All", "Play later"]);

    // Publish v2 indexes and run Check::Games with Wi-Fi.
    seed_retro_v2_with_ranks_and_collection(&bench);
    let asked_before = bench.fake.host.sites.asked().len();
    let turn_before = platforms::catalog_refresh_turn();
    bench.app.tick_homebrew(true, Instant::now());
    bench.app.check_by_hand(Checks::of(|check| check == Check::Games).unwrap());
    assert_ne!(platforms::catalog_refresh_turn(), turn_before);

    // Active GBA refreshes with new row, RA rank, collection.
    let v2 = list(&mut bench);
    assert_eq!((v2.check, v2.rows.total), (StoreCheck::Current, 3));
    assert_eq!((v2.rows.rows[0].name.as_str(), v2.rows.rows[0].platform.as_str()), ("Zorbel Run", "RA"));
    assert_eq!(v2.shelves, ["All", "RetroAchievements", "Cobalt Gems", "Play later"]);

    // Refresh fetched only GBA without double index requests.
    let new_asked = &bench.fake.host.sites.asked()[asked_before..];
    assert!(new_asked.iter().any(|url| url.ends_with("/tables/gba.tsv.gz")));
    assert!(new_asked.iter().any(|url| url.ends_with("/tables/gba.ranks.tsv.gz")));
    assert!(!new_asked.iter().any(|url| url.ends_with("/tables/snes.tsv.gz")));
    for suffix in ["/store.index.tsv", "/tables/index.tsv", "/tables/ranks.index.tsv"] {
        let count = new_asked.iter().filter(|url| url.ends_with(suffix)).count();
        assert_eq!(count, 1, "expected single fetch for {suffix}: {new_asked:?}");
    }

    // Unchanged Check::Games neither bumps turn nor reloads platform.
    let turn_after = platforms::catalog_refresh_turn();
    let retro_before = retro::turn();
    bench.app.check_by_hand(Checks::of(|check| check == Check::Games).unwrap());
    assert_eq!(platforms::catalog_refresh_turn(), turn_after);
    let asked_after_check = bench.fake.host.sites.asked().len();
    bench.screens_at_rest();
    assert_eq!(retro::turn(), retro_before);
    assert_eq!(bench.fake.host.sites.asked().len(), asked_after_check);
}

#[test]
fn retro_ranks_alone_show_ra_shelf_and_order_popular_without_extras_ranks() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-retro-ranks-only");
    seed_retro_v2_with_ranks_and_collection(&bench);
    choose_platform(&mut bench, "GBA");
    let shown = list(&mut bench);
    assert_eq!((shown.check, shown.rows.total), (StoreCheck::Current, 3));
    assert_eq!(shown.rows.rows[0].name, "Zorbel Run");
    assert_eq!(shown.rows.rows[0].platform, "RA");
    assert_eq!(shown.shelves, ["All", "RetroAchievements", "Cobalt Gems", "Play later"]);
}

#[test]
fn leaving_store_mid_refresh_retries_pending_turn_on_return() {
    let _serial = RETRO_TURN_TEST.locked();
    let served = games_site(&game_row("Zorbel Fennick", SAMPLE_TITLE, "Brindle Works"), &games_signer());
    let mut bench = Bench::on_console("store-refresh-cancel", &unchecked(), Fake::installed(OWN, served));
    seed_retro_v1(&bench);
    settle(&mut bench);
    bench.tap(Touch::Tab(Tab::Store));
    list(&mut bench);
    choose_platform(&mut bench, "GBA");
    assert_eq!(list(&mut bench).rows.total, 2);

    // Publish v2 and refresh signed indexes via Check::Games.
    seed_retro_v2_with_ranks_and_collection(&bench);
    bench.app.tick_homebrew(true, Instant::now());
    bench.app.check_by_hand(Checks::of(|check| check == Check::Games).unwrap());

    // Start GBA refresh, pause mid-flight, then leave Store.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.screens();
    assert!(bench.nav.store.retro.is_busy());
    bench.tap(Touch::Tab(Tab::Home));
    drop(held);
    bench.fake.workers.settle();
    bench.nav.tick(&bench.app, true);
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);

    // Returning to Store resumes the pending refresh cleanly.
    bench.tap(Touch::Tab(Tab::Store));
    let v2 = list(&mut bench);
    assert_eq!((v2.check, v2.rows.total), (StoreCheck::Current, 3));
    assert_eq!((v2.rows.rows[0].name.as_str(), v2.rows.rows[0].platform.as_str()), ("Zorbel Run", "RA"));
    assert_eq!(v2.shelves, ["All", "RetroAchievements", "Cobalt Gems", "Play later"]);
}

#[test]
fn failed_and_offline_refresh_do_not_loop_infinitely() {
    let _serial = RETRO_TURN_TEST.locked();
    let served = games_site(&game_row("Zorbel Fennick", SAMPLE_TITLE, "Brindle Works"), &games_signer());

    // Seed cached v1 GBA on SD, then reopen offline.
    let mut online = Bench::on_console("store-refresh-offline", &unchecked(), Fake::installed(OWN, served.clone()));
    seed_retro_v1(&online);
    settle(&mut online);
    online.tap(Touch::Tab(Tab::Store));
    list(&mut online);
    choose_platform(&mut online, "GBA");
    assert_eq!(list(&mut online).rows.total, 2);
    let sd = online.app.sd.clone();

    let mut offline_fake = Fake::new();
    offline_fake.host.web_error = Some(FetchError::NoNetwork);
    let mut off = Bench::on_fake(sd, offline_fake);
    settle(&mut off);
    off.tap(Touch::Tab(Tab::Store));
    list(&mut off);
    choose_platform(&mut off, "GBA");
    assert_eq!((list(&mut off).check, list(&mut off).rows.total), (StoreCheck::Current, 2));

    // Advance indexes via online check, then let offline Store react.
    seed_retro_v2_with_ranks_and_collection(&online);
    online.app.tick_homebrew(true, Instant::now());
    online.app.check_by_hand(Checks::of(|check| check == Check::Games).unwrap());

    let after_off = list(&mut off);
    assert_eq!((after_off.check, after_off.rows.total), (StoreCheck::Offline, 2));
    let off_turn = retro::turn();
    let off_asked = off.fake.host.sites.asked().len();
    for _ in 0..3 {
        off.screens();
    }
    off.screens_at_rest();
    assert_eq!(retro::turn(), off_turn);
    assert_eq!(off.fake.host.sites.asked().len(), off_asked);

    // Failed 503 refresh after Check::Games settles without looping.
    let mut fail = Bench::on_console("store-refresh-failed", &unchecked(), Fake::installed(OWN, served));
    seed_retro_v1(&fail);
    settle(&mut fail);
    fail.tap(Touch::Tab(Tab::Store));
    list(&mut fail);
    choose_platform(&mut fail, "GBA");
    assert_eq!(list(&mut fail).rows.total, 2);

    seed_retro_v2_with_ranks_and_collection(&fail);
    fail.app.tick_homebrew(true, Instant::now());
    fail.app.check_by_hand(Checks::of(|check| check == Check::Games).unwrap());
    let retro = StoreSources::production().retro_base_url;
    for suffix in ["tables/gba.tsv.gz", "tables/index.tsv"] {
        fail.fake
            .host
            .sites
            .serve(&format!("{retro}/{suffix}"), Site::File(Served { busy: usize::MAX, ..Served::default() }));
    }

    let after_fail = list(&mut fail);
    assert_eq!((after_fail.check, after_fail.rows.total), (StoreCheck::Failed, 2));
    let fail_turn = retro::turn();
    let fail_asked = fail.fake.host.sites.asked().len();
    for _ in 0..3 {
        fail.screens();
    }
    fail.screens_at_rest();
    assert_eq!(retro::turn(), fail_turn);
    assert_eq!(fail.fake.host.sites.asked().len(), fail_asked);
}
