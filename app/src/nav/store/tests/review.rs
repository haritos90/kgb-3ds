//! Regression tests for retro races, counts, and bookmarks.

use std::sync::atomic::Ordering;
use std::time::Duration;

use server::host::{Served, Site};
use server::lock::LockExt;
use server::message::Message;
use server::store::catalog::bookmarks;
use server::store::catalog::cache_fs::{BOOKMARKS_FILE, StoreCacheFs};
use server::store::catalog::sync::StoreSources;
use server::store::catalog::{BookmarkKey, StorePlatform};
use ui::model::controls::store::RETRY;
use ui::model::{Held, Key, Standing, StoreCheck, StoreFilter, Tab, Touch};
use ui::pace::Frames;

use super::games::gamed;
use super::kept::close;
use super::media::{detail_lines, seed_extras_online};
use super::platforms::{all_menu_rows, choose_platform, pack_gzip, seed_gba_online, serve_file, sha_hex};
use super::*;
use crate::nav::store::retro;
use crate::period::{FRAME, RETRY_PAUSE};
use crate::tests::updates::{extras_signer, retro_signer};

const SAMPLE_COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// Seeds signed retro tables for PS1, GB, SG-1000.
fn seed_extra_platforms(bench: &Bench) {
    let extras_pair = extras_signer();
    let retro_pair = retro_signer();
    let sources = StoreSources::with_keys(Some(*extras_pair.pk), *retro_pair.pk);
    let extras = &sources.extras_base_url;
    let retro = &sources.retro_base_url;

    let gb_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\n\
                  gb-hack\tCopper Mod\tUSA\t1995\tIndie\t1\n";
    let gb_gz = pack_gzip(gb_tsv.as_bytes());

    let ps1_tsv = "key\tname\tregion\tyear\tpublisher\tis_hack\n\
                   SLUS_007.07\tGranite Arc\tUSA\t1999\tBoreal Works\t0\n";
    let ps1_gz = pack_gzip(ps1_tsv.as_bytes());

    let sg_tsv = "key\tname\tregion\tyear\tpublisher\tsize\tcode\tis_hack\n\
                  deadbeef\tPine Circuit\tJPN\t1984\tHarbor Labs\t32768\tSG01\t0\n";
    let sg_gz = pack_gzip(sg_tsv.as_bytes());

    let retro_idx = format!(
        "table\trows\tsha256\tbytes\tpacked\n\
         gb\t1\t{}\t{}\t{}\n\
         psx\t1\t{}\t{}\t{}\n\
         sg1000\t1\t{}\t{}\t{}\n",
        sha_hex(gb_tsv.as_bytes()),
        gb_tsv.len(),
        gb_gz.len(),
        sha_hex(ps1_tsv.as_bytes()),
        ps1_tsv.len(),
        ps1_gz.len(),
        sha_hex(sg_tsv.as_bytes()),
        sg_tsv.len(),
        sg_gz.len(),
    );
    let retro_sig = retro_pair.sk.sign(retro_idx.as_bytes(), None);

    let cols_tsv = "kgb-collections\t1\n\
                    C\tsg-crc\tsg\ttop\tCRC Classics\tCoast Guild\thttps://example.org/c\t1\n\
                    M\tsg-crc\t1\tdeadbeef:32768\tMatched by size.\n\
                    C\tsg-code\tsg1000\tessential\tCode Picks\tHarbor Club\thttps://example.org/d\t1\n\
                    M\tsg-code\t1\tSG01\tMatched by code.\n";
    let cols_gz = pack_gzip(cols_tsv.as_bytes());
    let store_idx = format!(
        "kind\tkey\tsha256\traw_bytes\tpacked_bytes\tcount\textra\n\
         meta\tschema_version\t1\t0\t0\t0\t\n\
         meta\tsigned_at\t1700004000\t0\t0\t0\t\n\
         meta\t3dsdb_commit\t{SAMPLE_COMMIT}\t0\t0\t0\t\n\
         meta\tretro_index_sha256\t{}\t0\t0\t0\t\n\
         collections\tall\t{}\t{}\t{}\t2\tentries=2;packed_sha256={};path=collections.tsv.gz\n",
        sha_hex(retro_idx.as_bytes()),
        sha_hex(cols_tsv.as_bytes()),
        cols_tsv.len(),
        cols_gz.len(),
        sha_hex(&cols_gz),
    );
    let store_sig = extras_pair.sk.sign(store_idx.as_bytes(), None);

    serve_file(bench, &format!("{extras}/store.index.tsv"), store_idx.into_bytes());
    serve_file(bench, &format!("{extras}/store.index.tsv.sig"), store_sig.as_ref().to_vec());
    serve_file(bench, &format!("{extras}/collections.tsv.gz"), cols_gz);
    serve_file(bench, &format!("{retro}/tables/index.tsv"), retro_idx.into_bytes());
    serve_file(bench, &format!("{retro}/tables/index.tsv.sig"), retro_sig.as_ref().to_vec());
    serve_file(bench, &format!("{retro}/tables/gb.tsv.gz"), gb_gz);
    serve_file(bench, &format!("{retro}/tables/psx.tsv.gz"), ps1_gz);
    serve_file(bench, &format!("{retro}/tables/sg1000.tsv.gz"), sg_gz);
}

#[test]
fn stale_cancelled_load_never_wedges_cached_platform_and_drains_on_3ds() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-review-stale");
    seed_gba_online(&bench);
    choose_platform(&mut bench, "GBA");
    assert_eq!(list(&mut bench).rows.total, 3);

    // Hold GBA refresh while switching platforms.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    option(&mut bench, "Refresh");
    choose_platform(&mut bench, "PS1");
    choose_platform(&mut bench, "GBA");
    drop(held);
    bench.fake.workers.settle();
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);

    // Cached GBA reloads instead of wedging.
    let recovered = list(&mut bench);
    assert_eq!((recovered.check, recovered.rows.total), (StoreCheck::Current, 3));

    // Mid-load switch to 3DS drains the lane.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    option(&mut bench, "Refresh");
    choose_platform(&mut bench, "3DS");
    drop(held);
    bench.fake.workers.settle();
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    let back = list(&mut bench);
    assert_eq!(back.title, "");
    assert!(!bench.nav.store.retro.is_busy());
}

#[test]
fn retro_play_later_empty_state_picker_counts_and_cross_platform_jump() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-review-later");
    seed_gba_online(&bench);

    // Uncached SNES Play later keeps NotDownloaded.
    choose_platform(&mut bench, "SNES");
    let uncached = list(&mut bench);
    assert_eq!((uncached.check, uncached.has_table, uncached.counts.len()), (StoreCheck::NotDownloaded, false, 2));
    bench.tap(Touch::Filter(1));
    let snes_later = list(&mut bench);
    assert_eq!(
        (snes_later.filter, snes_later.is_narrowed, snes_later.has_table),
        (StoreFilter::PlayLater, false, false)
    );

    // Loaded GBA with zero bookmarks stays un-narrowed.
    choose_platform(&mut bench, "GBA");
    let ready = list(&mut bench);
    let later_idx = ready.shelves.len() - 1;
    bench.tap(Touch::Filter(later_idx));
    let empty_later = list(&mut bench);
    assert_eq!(
        (empty_later.filter, empty_later.is_narrowed, empty_later.has_table, empty_later.rows.total),
        (StoreFilter::PlayLater, false, true, 0)
    );

    // Bookmark Cobalt Drift on GBA and Amber Hollow on 3DS.
    bench.tap(Touch::Filter(0));
    list(&mut bench);
    option(&mut bench, "Add to Play later");
    choose_platform(&mut bench, "3DS");
    list(&mut bench);
    option(&mut bench, "Add to Play later");

    // On 3DS Play later, SELECT shows counts and jumps.
    bench.tap(Touch::Filter(3));
    list(&mut bench);
    bench.press(Key::Select);
    bench.screens_at_rest();
    let rows = all_menu_rows(&mut bench);
    let value_of = |name: &str| rows.iter().find(|(n, _)| n == name).unwrap().1.as_str();
    assert_eq!(value_of("3DS"), "Play later 1");
    assert_eq!(value_of("GBA"), "Play later 1");

    while at_cursor(&mut bench) != "GBA" {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
    let jumped = list(&mut bench);
    assert_eq!((jumped.title.as_str(), jumped.filter, jumped.rows.total), ("GBA", StoreFilter::PlayLater, 1));
    assert_eq!(jumped.rows.rows[0].name, "Cobalt Drift");
}

#[test]
fn ps1_dotted_serial_bookmarks_empty_shelves_and_collection_keys_work() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-review-keys");
    seed_extra_platforms(&bench);

    // Dotted PS1 key bookmarks and persists to bookmarks.txt.
    choose_platform(&mut bench, "PS1");
    assert_eq!(list(&mut bench).rows.rows[0].name, "Granite Arc");
    option(&mut bench, "Add to Play later");
    assert_eq!(list(&mut bench).rows.rows[0].standing, Standing::Listed);

    // Empty GB table keeps shelf names and counts equal.
    choose_platform(&mut bench, "GB");
    let empty_gb = list(&mut bench);
    assert_eq!(empty_gb.shelves, ["All", "Play later"]);
    assert_eq!(empty_gb.counts, [0, 0]);

    // SG-1000 matches alias, crc:size, and code in Details.
    bench.press(Key::Select);
    while at_cursor(&mut bench) != "More systems…" {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
    while at_cursor(&mut bench) != "SG-1000" {
        bench.press(Key::Down);
    }
    bench.press(Key::A);
    assert_eq!(list(&mut bench).rows.total, 1);
    let info = details(&mut bench);
    assert_eq!(value(&info, "CRC Classics"), Some("#1 · Matched by size."));
    assert_eq!(value(&info, "Code Picks"), Some("#1 · Matched by code."));

    let sd = close(bench);
    let saved = StoreCacheFs::default().load_bookmarks(sd.as_ref(), None).unwrap();
    assert!(saved.contains(&BookmarkKey::for_platform(StorePlatform::PlayStation, "SLUS_007.07").unwrap()));
}

#[test]
fn cached_search_counts_homebrew_skip_and_unreadable_bookmarks() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-review-perf");
    seed_gba_online(&bench);
    choose_platform(&mut bench, "GBA");
    assert_eq!(list(&mut bench).rows.total, 3);

    // Cached shelf counts update accurately for live search.
    search(&mut bench, "cobalt");
    let found = list(&mut bench);
    assert_eq!(found.shelves.len(), found.counts.len());
    assert_eq!(found.counts, [1, 1, 1, 1, 1, 0, 0]);
    bench.press(Key::B);

    // Persisted GBA stays unloaded on Homebrew only.
    let sd = close(bench);
    let mut reopened = Bench::on(sd);
    settle(&mut reopened);
    reopened.tap(Touch::Tab(Tab::Homebrew));
    reopened.screens_at_rest();
    assert!(!reopened.nav.store.retro.has_table());
    reopened.tap(Touch::Tab(Tab::Store));
    assert_eq!(list(&mut reopened).rows.total, 3);

    // Unreadable bookmarks file logs once without wedging Store.
    let sd = close(reopened);
    sd.write_all(BOOKMARKS_FILE, &vec![b'x'; 70 << 10]).unwrap();
    let mut broken = Bench::on(sd);
    settle(&mut broken);
    broken.tap(Touch::Tab(Tab::Store));
    assert_eq!(list(&mut broken).rows.total, 3);
    let locale = crate::language::locale();
    let failed_logs = broken
        .app
        .state
        .with_log_since(0, |fresh| fresh.lines.filter(|line| line.text(locale).contains(BOOKMARKS_FILE)).count());
    assert_eq!(failed_logs, 1);
}

#[test]
fn leaving_store_cancels_media_and_no_thread_keeps_shard_cache() {
    let mut bench = gamed("store-review-media-hold");
    seed_extras_online(&bench);
    list(&mut bench);
    let first = detail_lines(&mut bench).join(" ");
    assert!(first.contains("Sunlit trails wind across the amber cliffs."), "{first}");

    // Leaving Store cancels in-flight description worker.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.press(Key::Down);
    option(&mut bench, "Details");
    bench.screens();
    bench.tap(Touch::Tab(Tab::Home));
    assert!(bench.nav.store.media.is_desc_stopped());
    drop(held);
    bench.fake.workers.settle();
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    bench.tap(Touch::Tab(Tab::Store));
    leave(&mut bench);

    // Simulate NoThread, then check warm RAM cache.
    bench.fake.is_full.store(true, Ordering::Relaxed);
    option(&mut bench, "Details");
    bench.screens();
    leave(&mut bench);
    bench.fake.is_full.store(false, Ordering::Relaxed);
    bench.press(Key::Up);
    let asked_before = bench.fake.host.sites.asked().len();
    let again = detail_lines(&mut bench).join(" ");
    assert!(again.contains("Sunlit trails wind across the amber cliffs."), "{again}");
    assert_eq!(bench.fake.host.sites.asked().len(), asked_before);
}

#[test]
fn retro_stamp_moves_when_tick_drains_load_and_logs_failures() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-review-stamp");
    seed_gba_online(&bench);

    // Hold GBA auto-fetch, drain via tick, verify stamp moves.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    choose_platform(&mut bench, "GBA");
    let Top::Store(loading) = bench.screens().0.body else { panic!("not Store list") };
    assert_eq!(loading.check, StoreCheck::Checking);
    let stamp_before = bench.nav.pace(&bench.app, &bench.view);
    drop(held);
    bench.fake.workers.settle();
    bench.nav.tick(&bench.app, true);
    let stamp_after = bench.nav.pace(&bench.app, &bench.view);
    assert_ne!(stamp_after, stamp_before);
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    let loaded = list(&mut bench);
    assert_eq!((loaded.check, loaded.rows.total), (StoreCheck::Current, 3));

    // Leaving Store mid-load cancels and resumes cleanly on return.
    let mut cancel_bench = gamed("store-review-cancel");
    seed_extra_platforms(&cancel_bench);
    cancel_bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = cancel_bench.fake.lane_pause.hold();
    choose_platform(&mut cancel_bench, "PS1");
    let Top::Store(ps1_loading) = cancel_bench.screens().0.body else { panic!("not Store list") };
    assert_eq!(ps1_loading.check, StoreCheck::Checking);
    cancel_bench.tap(Touch::Tab(Tab::Home));
    drop(held);
    cancel_bench.fake.workers.settle();
    cancel_bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    cancel_bench.tap(Touch::Tab(Tab::Store));
    let ps1 = list(&mut cancel_bench);
    assert_eq!((ps1.check, ps1.rows.total), (StoreCheck::Current, 1));

    // Real sync error lands on Failed, offers Retry, logs once.
    let mut fail_bench = gamed("store-review-fail");
    let retro_url = format!("{}/tables/index.tsv", StoreSources::production().retro_base_url);
    fail_bench.fake.host.sites.serve(&retro_url, Site::File(Served { busy: usize::MAX, ..Served::default() }));
    fail_bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = fail_bench.fake.lane_pause.hold();
    choose_platform(&mut fail_bench, "SNES");
    fail_bench.screens();
    let fail_stamp_before = fail_bench.nav.pace(&fail_bench.app, &fail_bench.view);
    drop(held);
    fail_bench.fake.workers.settle();
    fail_bench.nav.tick(&fail_bench.app, true);
    assert_ne!(fail_bench.nav.pace(&fail_bench.app, &fail_bench.view), fail_stamp_before);
    fail_bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    assert_eq!(list(&mut fail_bench).check, StoreCheck::Failed);
    assert_eq!(panel(&mut fail_bench).actions[1].binding, RETRY);
    let screens = fail_bench.screens();
    let labels: Vec<&str> = screens.0.hints.iter().map(|hint| hint.label.as_ref()).collect();
    assert_eq!(labels, ["Options", "Platform"]);
    assert_eq!(crate::nav::light(Some(Held::Key(Key::A)), screens).1.held, Some(Held::Key(Key::A)));
    let locale = crate::language::locale();
    let logged: Vec<String> = fail_bench.app.state.with_log_since(0, |fresh| {
        fresh
            .lines
            .filter(|line| line.note.message == Message::GamesCheckFailed)
            .map(|line| line.text(locale))
            .collect()
    });
    assert_eq!(logged.len(), 1, "{logged:?}");
    assert!(logged[0].contains("503"), "{logged:?}");
    let asked_after_fail = fail_bench.fake.host.sites.asked().len();
    fail_bench.screens_at_rest();
    assert_eq!(fail_bench.fake.host.sites.asked().len(), asked_after_fail);
}

#[test]
fn closing_blocks_and_cancels_retro_autofetch_and_turns_bump_on_transitions() {
    let _serial = RETRO_TURN_TEST.locked();

    // Closing blocks both auto-fetch on visit and manual start_load.
    let mut blocked = gamed("store-review-closing-block");
    seed_gba_online(&blocked);
    assert!(blocked.app.state.begin_closing());
    let turn_before_plat = retro::turn();
    choose_platform(&mut blocked, "GBA");
    assert_ne!(retro::turn(), turn_before_plat);
    blocked.screens();
    assert!(blocked.fake.host.sites.asked().is_empty());
    assert!(!blocked.nav.store.retro.is_busy() && !blocked.nav.store.retro.has_table());
    blocked.nav.store.retro.start_load(&blocked.app, true);
    assert!(blocked.fake.host.sites.asked().is_empty());
    assert!(!blocked.nav.store.retro.is_busy());

    // Closing cancels in-flight retro load before network or writes.
    let mut inflight = gamed("store-review-closing-inflight");
    seed_gba_online(&inflight);
    inflight.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = inflight.fake.lane_pause.hold();
    choose_platform(&mut inflight, "GBA");
    inflight.screens();
    assert!(inflight.nav.store.retro.is_busy());
    assert!(inflight.app.state.begin_closing());
    drop(held);
    inflight.fake.workers.settle();
    inflight.nav.tick(&inflight.app, true);
    inflight.fake.lanes_apart.store(false, Ordering::Relaxed);
    assert!(inflight.fake.host.sites.asked().is_empty());
    assert!(inflight.app.sd.read_all(&StoreCacheFs::default().retro_index_path()).is_err());
    assert!(!inflight.nav.store.retro.is_busy() && !inflight.nav.store.retro.has_table());

    // Leaving Store bumps turn when cancelling an active load.
    let mut turns = gamed("store-review-turns");
    seed_gba_online(&turns);
    turns.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = turns.fake.lane_pause.hold();
    choose_platform(&mut turns, "GBA");
    turns.screens();
    assert!(turns.nav.store.retro.is_busy());
    let spawns = turns.fake.lane_spawns.load(Ordering::Acquire);
    turns.press(Key::X);
    assert_eq!(turns.fake.lane_spawns.load(Ordering::Acquire), spawns);
    let turn_before_cancel = retro::turn();
    turns.tap(Touch::Tab(Tab::Home));
    assert_ne!(retro::turn(), turn_before_cancel);
    drop(held);
    turns.fake.workers.settle();
    turns.fake.lanes_apart.store(false, Ordering::Relaxed);

    // Failed lane spawn rolls back to Idle and bumps turn.
    turns.tap(Touch::Tab(Tab::Store));
    choose_platform(&mut turns, "SNES");
    assert_eq!(list(&mut turns).check, StoreCheck::NotDownloaded);
    turns.fake.is_full.store(true, Ordering::Relaxed);
    let turn_before_rollback = retro::turn();
    turns.press(Key::X);
    assert_ne!(retro::turn(), turn_before_rollback);
    assert_eq!(turns.nav.store.retro.check(), StoreCheck::Reading);
    turns.fake.is_full.store(false, Ordering::Relaxed);
}

#[test]
fn idle_retro_spawn_refusal_does_not_spin_turn_pace_or_frames() {
    let _serial = RETRO_TURN_TEST.locked();
    let mut bench = gamed("store-review-no-spin");
    seed_gba_online(&bench);
    // Load bookmarks via picker before filling all worker slots.
    bench.press(Key::Select);
    bench.screens_at_rest();
    while at_cursor(&mut bench) != "GBA" {
        bench.press(Key::Down);
    }
    bench.fake.is_full.store(true, Ordering::Relaxed);
    bench.press(Key::A);

    let mut checked = false;
    for _ in 0..4 {
        let external = (play_later::turn(), bookmarks::turn(), time::now() / 60);
        let frame_start = Instant::now().checked_sub(Duration::from_millis(80)).unwrap();
        let mut frames = Frames::new(FRAME, frame_start);
        let pace_before = bench.nav.pace(&bench.app, &bench.view);
        assert!(frames.is_due(pace_before, true, frame_start));
        let turn_before = retro::turn();
        let _ = bench.screens();
        assert_eq!(retro::turn(), turn_before);
        crate::nav::retry_refused(bench.app.signals, &mut frames);

        let mut pace_after = bench.nav.pace(&bench.app, &bench.view);
        for _ in 0..3 {
            let _ = bench.screens();
            assert_eq!(retro::turn(), turn_before);
            assert!(bench.app.signals.take_refused());
            pace_after = bench.nav.pace(&bench.app, &bench.view);
        }
        let early = frame_start + RETRY_PAUSE + Duration::from_millis(5);
        let due_early = frames.is_due(pace_after, false, early);
        if external != (play_later::turn(), bookmarks::turn(), time::now() / 60) {
            continue;
        }
        assert_eq!(pace_after, pace_before);
        assert!(!due_early, "refused idle retry spun before RETRY_PAUSE expired");
        let after_pause = Instant::now() + RETRY_PAUSE + Duration::from_millis(5);
        assert!(frames.is_due(pace_after, false, after_pause));
        checked = true;
        break;
    }
    assert!(checked);

    bench.fake.is_full.store(false, Ordering::Relaxed);
    let ready = list(&mut bench);
    assert_eq!((ready.check, ready.rows.total), (StoreCheck::Current, 3));
}
