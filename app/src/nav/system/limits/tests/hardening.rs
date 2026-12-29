//! Regression tests for cross-tab harvest, settling, races, and scrolling.

use std::sync::atomic::Ordering;

use server::lock::LockExt;
use server::platform::{Media, Title, Titles};
use ui::Label;
use ui::model::{Bottom, Key, Tab, Tone, Top, Touch};
use ui::screens::MENU_WINDOW;

use super::offload::{GB_ROM, SAFE_ID_A, SAFE_ID_B, SNES_ROM, move_to_row, rom_icon};
use super::plat::live_bench;
use super::{game, open_limits, sd_id};
use crate::language;
use crate::platform::Platform;
use crate::tests::wait_until;

#[test]
fn offload_harvests_and_reloads_titles_when_user_switches_to_home_tab() {
    // Happy path: finish offload while viewing Tab::Home.
    let (mut bench, plat) = live_bench("limits_cross_tab_happy");
    plat.seed(&[rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010")]);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens();
    bench.tap(Touch::Tab(Tab::System));
    open_limits(&mut bench);

    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.press(Key::A);
    bench.press(Key::Y);
    wait_until(|| bench.fake.lane_pause.is_reached(), "offload worker paused");

    // Leave System for Home before the worker completes.
    bench.tap(Touch::Tab(Tab::Home));
    bench.screens();
    assert!(bench.nav.system.limits.is_busy());
    let stamp_before = bench.app.plat.titles_stamp();
    drop(held);
    wait_until(
        || {
            bench.screens();
            !bench.nav.system.limits.is_busy()
        },
        "offload harvested while on Home tab",
    );
    assert_eq!(*bench.fake.deleted.locked(), [SAFE_ID_A]);
    assert_ne!(bench.app.plat.titles_stamp(), stamp_before, "titles refreshed on Home");
    assert_eq!(bench.app.plat.with_known_titles_now(|all, _| all.is_empty()), Some(true));

    // Delete-failure path: refusal toast surfaces while on Tab::Home.
    let (mut fail_bench, fail_plat) = live_bench("limits_cross_tab_fail");
    fail_plat.fail_delete.store(true, Ordering::Release);
    fail_plat.seed(&[rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010")]);
    open_limits(&mut fail_bench);

    fail_bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = fail_bench.fake.lane_pause.hold();
    fail_bench.press(Key::A);
    fail_bench.press(Key::Y);
    wait_until(|| fail_bench.fake.lane_pause.is_reached(), "failing offload paused");

    fail_bench.tap(Touch::Tab(Tab::Home));
    fail_bench.screens();
    drop(held);
    wait_until(
        || {
            fail_bench.screens();
            !fail_bench.nav.system.limits.is_busy()
        },
        "failed offload harvested while on Home tab",
    );
    assert!(fail_bench.app.refusals.take_toast().is_some(), "refusal toast raised on Home");
}

#[test]
fn active_offload_marks_app_at_work_and_settling_until_completion() {
    let (mut bench, plat) = live_bench("limits_settling");
    bench.app.should_serve = false;
    plat.seed(&[rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010")]);
    open_limits(&mut bench);
    assert!(!bench.app.is_at_work() && !bench.app.is_settling());

    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    bench.press(Key::A);
    bench.press(Key::Y);
    wait_until(|| bench.fake.lane_pause.is_reached(), "offload worker paused");

    assert!(bench.app.is_at_work() && bench.app.is_settling(), "active offload blocks shutdown");
    drop(held);
    wait_until(
        || {
            bench.screens();
            !bench.app.is_settling() && !bench.nav.system.limits.is_busy()
        },
        "offload settled cleanly",
    );
    assert!(!bench.app.is_at_work() && !bench.app.is_settling());
}

#[test]
fn y_confirm_ignored_when_stamp_lags_and_core_change_closes_confirm() {
    let (mut bench, plat) = live_bench("limits_toctou_and_core");
    plat.seed(&[rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010")]);
    open_limits(&mut bench);
    bench.screens();

    // Open confirm, then hold Listing::held locked so snapshot lags stamp.
    bench.press(Key::A);
    assert!(matches!(bench.screens().1.body, Bottom::Notice(_)));
    bench.nav.system.limits.candidates_stamp = Some(bench.app.plat.titles_stamp().wrapping_sub(1));
    let listing = bench.fake.clone();
    listing.listing().with(|_| {
        assert!(bench.app.plat.knows_titles());
        assert!(bench.app.plat.with_known_titles_now(|_, _| ()).is_none());
        assert!(bench.nav.system.is_moving(&bench.app), "contended snapshot keeps redrawing");
        bench.press(Key::Y);
        assert!(bench.nav.system.limits.offload.is_confirming(), "contended Y keeps confirm");
        assert!(!bench.nav.system.limits.is_busy(), "contended Y never spawns offload");
    });
    assert!(bench.fake.deleted.locked().is_empty(), "lagged stamp ignores Y");

    // Replacing core in HostSystem closes confirm on next reconcile.
    bench.fake.host.delete_title(SAFE_ID_A, Media::Sd).unwrap();
    bench.fake.host.add_title(rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2005"));
    plat.sync_listing();
    bench.press(Key::Y);
    assert!(matches!(bench.screens().1.body, Bottom::Menu(_)), "core change closes confirm");
    assert!(bench.fake.deleted.locked().is_empty(), "stale core Y never deletes");
}

#[test]
fn is_behind_keeps_limits_moving_until_snapshot_catches_up() {
    let (mut bench, plat) = live_bench("limits_is_behind");
    plat.seed(&[rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010")]);
    open_limits(&mut bench);
    bench.screens();

    assert!(!bench.nav.system.limits.is_behind(&bench.app, true));
    assert!(!bench.nav.system.is_moving(&bench.app));

    // Simulate a contended try_locked where candidates_stamp lags titles_stamp.
    bench.nav.system.limits.candidates_stamp = Some(bench.app.plat.titles_stamp().wrapping_sub(1));
    assert!(bench.nav.system.limits.is_behind(&bench.app, true));
    assert!(bench.nav.system.is_moving(&bench.app), "lagged snapshot keeps redrawing");

    // Next frame refreshes snapshot and returns to idle.
    bench.screens();
    assert!(!bench.nav.system.limits.is_behind(&bench.app, true));
    assert!(!bench.nav.system.is_moving(&bench.app));
}

#[test]
fn transient_unread_window_after_offload_preserves_snapshot_without_wipe() {
    let (mut bench, plat) = live_bench("limits_async_rescan");
    plat.defer_recheck.store(true, Ordering::Release);

    let mut titles: Vec<Title> = (0..288u32).map(|i| game(sd_id(i), Media::Sd, "Filler")).collect();
    titles.push(rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010"));
    titles.push(rom_icon(SAFE_ID_B, "Meadow Dash", GB_ROM, "gambatte"));
    plat.seed(&titles);
    open_limits(&mut bench);

    move_to_row(&mut bench, "Pixel Quest");
    bench.press(Key::A);
    bench.press(Key::Y);

    // Harvest offload while Listing stays transiently unread after forget_titles.
    let (mid_top, mid_bottom) = bench.screens();
    assert!(!bench.app.plat.knows_titles(), "listing transiently unread during rescan");
    let Top::Readings(mid_readings) = mid_top.body else { panic!("expected Readings") };
    assert_eq!(mid_readings.rows[0].value, "289 of 300", "no flash to Not read yet");
    assert_eq!(mid_readings.rows[0].tone, Tone::Plain);
    assert_eq!(mid_readings.rows[5].value, "1 game");
    let Bottom::Menu(mid_menu) = mid_bottom.body else { panic!("expected detail menu") };
    let mid_names: Vec<&str> = mid_menu.rows.rows.iter().map(|row| row.name.as_str()).collect();
    assert!(!mid_names.contains(&language::text(Label::LimitsUnreadOpen)), "must not wipe to unread");
    assert!(!mid_names.contains(&"Pixel Quest"), "offloaded row removed immediately");
    assert!(mid_names.contains(&"Meadow Dash"), "remaining candidate preserved");

    // Once background rescan finishes, authoritative counts and actions resume.
    plat.sync_listing();
    let (done_top, done_bottom) = bench.screens();
    let Top::Readings(done_readings) = done_top.body else { panic!("expected Readings") };
    assert_eq!(done_readings.rows[0].value, "289 of 300");
    let Bottom::Menu(done_menu) = done_bottom.body else { panic!("expected detail menu") };
    let meadow = done_menu.rows.rows.iter().find(|row| row.name == "Meadow Dash").unwrap();
    assert!(meadow.is_enabled, "candidate re-enabled after rescan");
}

#[test]
fn stepping_up_onto_first_guidance_row_reveals_guidance_heading() {
    let (mut bench, plat) = live_bench("limits_guidance_reveal");
    let titles: Vec<Title> = (0..8u32)
        .map(|i| {
            rom_icon(
                SAFE_ID_A + (u64::from(i) << 8),
                &format!("Game {i}"),
                &format!("/roms/snes/g{i}.sfc"),
                "snes9x2010",
            )
        })
        .collect();
    plat.seed(&titles);
    open_limits(&mut bench);
    bench.screens();

    // Jump past first guidance row, then step Up.
    let guidance_heading = 9;
    let first_guidance = guidance_heading + 1;
    let total = 13;
    bench.nav.system.limits.place.jump(first_guidance + 1, total, MENU_WINDOW);
    bench.press(Key::Up);
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("expected detail menu") };
    assert_eq!(bench.nav.system.limits.place.cursor(), first_guidance);
    assert!(menu.rows.first <= guidance_heading, "Guidance heading stays visible above its first row");
    assert!(
        menu.rows
            .rows
            .iter()
            .any(|row| row.tone == Tone::Heading && row.name == language::text(Label::LimitsGroupGuidance))
    );
}
