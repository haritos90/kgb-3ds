//! Interactive offload, safety guard, busy, and modal lifecycle tests.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use server::emu::prefs::{self, LaunchTarget, Prefs};
use server::failure::Failure;
use server::lock::LockExt;
use server::platform::{CoreInfo, CoreMode, Media, Runner, Starts, Title, Titles};
use server::retroarch::Core;
use ui::Label;
use ui::model::{Bottom, Key, Tab, Tone, Top, Touch};

use super::super::offload::ConfirmState;
use super::plat::{live_bench, live_bench_with};
use super::{dsiware_id, game, open_limits, sd_id};
use crate::language;
use crate::tests::{Bench, wait_until};
use crate::whole::FsExt;

pub(super) const SAFE_ID_A: u64 = 0x0004_0000_0F12_3400;
pub(super) const SAFE_ID_B: u64 = 0x0004_0000_0F12_3500;
const SAFE_ID_FWD_SHARED: u64 = 0x0004_0000_0F20_0100;
const SAFE_ID_FWD_CARD: u64 = 0x0004_0000_0F20_0200;
const SAFE_ID_OWN: u64 = 0x0004_0000_0F20_0300;
pub(super) const SNES_ROM: &str = "/roms/snes/pixel_quest.sfc";
const SNES_SAVE: &str = "/retroarch/cores/savefiles/Snes9x 2010/pixel_quest.srm";
pub(super) const GB_ROM: &str = "/roms/gb/meadow_dash.gb";
const SIBLING_ROM: &str = "/roms/gb/starlight_harbor.gb";

pub(super) fn rom_icon(id: u64, name: &str, path: &str, core: &str) -> Title {
    let mut title = game(id, Media::Sd, name);
    title.size = 4096;
    title.starts = Some(Arc::new(Starts {
        path: path.into(),
        is_there: Some(true),
        code: String::new(),
        runner: Runner::Core(CoreInfo { key: core.into(), version: Some(1), mode: CoreMode::Own }),
    }));
    title
}

pub(super) fn move_to_row(bench: &mut Bench, target: &str) {
    for _ in 0..20 {
        let (_, bottom) = bench.screens();
        let Bottom::Menu(menu) = bottom.body else { panic!("expected detail menu") };
        if menu.rows.cursor.and_then(|i| menu.rows.rows.get(i)).is_some_and(|row| row.name == target) {
            return;
        }
        bench.press(Key::Down);
    }
    panic!("row `{target}` not selected");
}

#[test]
fn actionable_rom_icon_opens_confirm_and_b_cancels_without_deleting() {
    let (mut bench, plat) = live_bench("limits_confirm_cancel");
    plat.seed(&[rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010")]);
    open_limits(&mut bench);

    let (top, bottom) = bench.screens();
    assert!(
        top.hints
            .iter()
            .any(|item| item.keys.as_ref() == [Key::A] && item.label.as_ref() == language::text(Label::ButtonMove))
    );
    let Bottom::Menu(menu) = bottom.body else { panic!("expected detail menu") };
    assert_eq!(menu.rows.cursor, Some(1));
    assert_eq!(menu.rows.rows[1].name, "Pixel Quest");
    assert_eq!(menu.rows.rows[1].tone, Tone::Good);
    assert!(menu.rows.rows[1].is_enabled);

    // Pressing A opens the 1-step confirmation notice.
    let idle_stamp = bench.nav.system.limits.stamp(ui::pace::Stamp::default());
    bench.press(Key::A);
    let confirm_stamp = bench.nav.system.limits.stamp(ui::pace::Stamp::default());
    assert_ne!(idle_stamp, confirm_stamp, "confirm modal updates stamp");
    let (confirm_top, confirm_bottom) = bench.screens();
    assert!(matches!(confirm_top.body, Top::Readings(_)));
    assert_eq!(bench.nav.system.limits.controls().len(), 2);
    let labels: Vec<(&[Key], &str)> =
        confirm_top.hints.iter().map(|item| (item.keys.as_ref(), item.label.as_ref())).collect();
    assert_eq!(labels, vec![(&[Key::B][..], language::text(Label::ControlCancel))]);
    let Bottom::Notice(notice) = confirm_bottom.body else { panic!("expected confirm notice") };
    assert_eq!(notice.title, language::text(Label::LimitsOffloadTitle));
    assert_eq!(notice.lines[0].text, "Pixel Quest");
    assert_eq!(notice.lines[1].text, language::text(Label::LimitsOffloadIconOnly));
    assert_eq!(notice.lines[2].text, language::text(Label::LimitsOffloadKeeps));
    assert_eq!(notice.actions.len(), 2);
    assert_eq!(
        (notice.actions[0].key, notice.actions[0].label.as_str()),
        (Key::B, language::text(Label::ButtonCancel))
    );
    assert_eq!(
        (notice.actions[1].key, notice.actions[1].label.as_str()),
        (Key::Y, language::text(Label::ButtonMoveToRomFolder))
    );

    // Pressing B cancels without deleting or changing prefs.
    bench.press(Key::B);
    let (_, after_cancel) = bench.screens();
    assert!(matches!(after_cancel.body, Bottom::Menu(_)));
    assert!(bench.fake.deleted.locked().is_empty());
    assert!(bench.app.emu_prefs.current().game(SNES_ROM).is_none());

    // Tapping the actionable row also opens the confirm notice.
    bench.tap(Touch::Row(1));
    assert!(matches!(bench.screens().1.body, Bottom::Notice(_)));
    bench.press(Key::B);
    assert!(matches!(bench.screens().1.body, Bottom::Menu(_)));
}

#[test]
fn confirm_with_y_uninstalls_wrapper_preserves_rom_merges_prefs_and_refreshes_counts() {
    let (mut bench, plat) = live_bench("limits_offload_happy");

    // Seed sibling preference and save file on SD.
    let mut initial_prefs = Prefs::default();
    assert!(initial_prefs.set_game(SIBLING_ROM, LaunchTarget::RomFolder { core: Some("gambatte".into()) }));
    bench.app.emu_prefs.apply(&bench.app, initial_prefs);
    wait_until(
        || {
            bench.app.tick(false);
            bench.app.emu_prefs.is_free()
        },
        "initial prefs saved",
    );
    bench.app.sd.mkdirs(server::paths::parent(SNES_SAVE)).unwrap();
    bench.app.sd.write_all(SNES_SAVE, b"snes-save-data").unwrap();

    // Seed 290 SD titles with two safe wrappers.
    let mut titles: Vec<Title> = (0..288u32).map(|i| game(sd_id(i), Media::Sd, "Filler")).collect();
    titles.push(rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010"));
    titles.push(rom_icon(SAFE_ID_B, "Meadow Dash", GB_ROM, "gambatte"));
    plat.seed(&titles);
    open_limits(&mut bench);

    let (before_top, _) = bench.screens();
    let Top::Readings(before_readings) = before_top.body else { panic!("expected Readings") };
    assert_eq!(before_readings.rows[0].value, "290 of 300 · Nearly full");
    assert_eq!(before_readings.rows[0].tone, Tone::Warn);
    assert_eq!(before_readings.rows[5].value, "2 games");

    move_to_row(&mut bench, "Pixel Quest");
    bench.press(Key::A);
    assert!(matches!(bench.screens().1.body, Bottom::Notice(_)));
    bench.press(Key::Y);
    wait_until(
        || {
            bench.screens();
            !bench.nav.system.limits.is_busy()
        },
        "offload job finished",
    );

    // Wrapper deleted, ROM and save untouched, prefs merged cleanly.
    assert_eq!(*bench.fake.deleted.locked(), [SAFE_ID_A]);
    assert_eq!(bench.app.sd.read_all(SNES_ROM).unwrap(), b"rom-payload");
    assert_eq!(bench.app.sd.read_all(SNES_SAVE).unwrap(), b"snes-save-data");
    let expected_snes = LaunchTarget::RomFolder { core: Some("snes9x2010".into()) };
    let expected_sibling = LaunchTarget::RomFolder { core: Some("gambatte".into()) };
    let live = bench.app.emu_prefs.current();
    assert_eq!(live.game(SNES_ROM), Some(&expected_snes));
    assert_eq!(live.game(SIBLING_ROM), Some(&expected_sibling));
    let disk = prefs::load(bench.app.sd.as_ref()).unwrap();
    assert_eq!(disk.game(SNES_ROM), Some(&expected_snes));
    assert_eq!(disk.game(SIBLING_ROM), Some(&expected_sibling));

    // HOME count drops to 289; offloaded game disappears.
    let (after_top, after_bottom) = bench.screens();
    let Top::Readings(after_readings) = after_top.body else { panic!("expected Readings") };
    assert_eq!(after_readings.rows[0].value, "289 of 300");
    assert_eq!(after_readings.rows[0].tone, Tone::Plain);
    assert_eq!(after_readings.rows[2].value, "11");
    assert_eq!(after_readings.rows[5].value, "1 game");
    let Bottom::Menu(after_menu) = after_bottom.body else { panic!("expected detail menu") };
    let names: Vec<&str> = after_menu.rows.rows.iter().map(|row| row.name.as_str()).collect();
    assert!(!names.contains(&"Pixel Quest"));
    assert!(names.contains(&"Meadow Dash"));
}

#[test]
fn non_safe_protected_forwarders_and_dsiware_are_not_actionable() {
    let (mut bench, plat) = live_bench_with("limits_non_actionable", Some((SAFE_ID_OWN, Media::Sd)));

    let non_safe_icon = rom_icon(sd_id(11), "Legacy Icon", "/roms/snes/legacy.sfc", "snes9x2010");
    let own_icon = rom_icon(SAFE_ID_OWN, "Own App", "/roms/snes/own.sfc", "snes9x2010");
    let protected_ra = rom_icon(Core::by_key("gambatte").unwrap().title_id(), "Gambatte", GB_ROM, "gambatte");
    let mut shared_fwd = game(SAFE_ID_FWD_SHARED, Media::Sd, "Orbit Runner");
    shared_fwd.starts = Some(Arc::new(Starts {
        path: "/roms/snes/orbit.sfc".into(),
        is_there: Some(true),
        code: String::new(),
        runner: Runner::Core(CoreInfo { key: "snes9x2010".into(), version: None, mode: CoreMode::Shared }),
    }));
    let mut card_fwd = game(SAFE_ID_FWD_CARD, Media::Sd, "Card Runner");
    card_fwd.starts = Some(Arc::new(Starts {
        path: "/roms/nds/card_runner.nds".into(),
        is_there: Some(true),
        code: String::new(),
        runner: Runner::Card,
    }));
    let mut dsi_fwd = game(dsiware_id(5), Media::Nand, "Sky Drift");
    dsi_fwd.starts = Some(Arc::new(Starts {
        path: "/roms/nds/sky_drift.nds".into(),
        is_there: Some(true),
        code: String::new(),
        runner: Runner::Card,
    }));

    plat.seed(&[non_safe_icon, own_icon, protected_ra, shared_fwd, card_fwd, dsi_fwd]);
    open_limits(&mut bench);

    // Protected RetroArch core is filtered out; others stay read-only.
    let (_, initial_bottom) = bench.screens();
    let Bottom::Menu(initial_menu) = initial_bottom.body else { panic!("expected detail menu") };
    assert!(!initial_menu.rows.rows.iter().any(|row| row.name == "Gambatte"));

    // Walk every navigable row (candidates + guidance); headings stay skipped.
    let mut seen_names = Vec::new();
    for _ in 0..10 {
        let (top, bottom) = bench.screens();
        assert!(
            !top.hints.iter().any(|item| item.keys.as_ref() == [Key::A]),
            "A must stay hidden on non-actionable rows"
        );
        let Bottom::Menu(menu) = bottom.body else { panic!("expected detail menu") };
        let selected = menu.rows.cursor.and_then(|i| menu.rows.rows.get(i)).expect("cursor on non-heading row");
        assert_ne!(selected.tone, Tone::Heading, "cursor must never rest on heading");
        seen_names.push(selected.name.clone());
        bench.press(Key::A);
        assert!(matches!(bench.screens().1.body, Bottom::Menu(_)), "A must never open notice on non-actionable row");
        bench.press(Key::Down);
    }
    assert!(seen_names.iter().any(|name| name == "Legacy Icon"));
    assert!(seen_names.iter().any(|name| name == "Orbit Runner"));
    assert!(seen_names.iter().any(|name| name == "Card Runner"));
    assert!(seen_names.iter().any(|name| name == "Sky Drift"));
    assert!(seen_names.iter().any(|name| name == language::text(Label::LimitsGuideRoms)));
    assert!(bench.fake.deleted.locked().is_empty());
}

#[test]
fn busy_blocks_duplicate_start_and_leave_or_stale_stamp_closes_confirm() {
    let (mut bench, plat) = live_bench("limits_busy_and_stale");
    plat.seed(&[
        rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010"),
        rom_icon(SAFE_ID_B, "Meadow Dash", GB_ROM, "gambatte"),
    ]);
    open_limits(&mut bench);

    // Pause offload worker to inspect busy state.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let held = bench.fake.lane_pause.hold();
    let idle_stamp = bench.nav.system.limits.stamp(ui::pace::Stamp::default());
    move_to_row(&mut bench, "Meadow Dash");
    bench.press(Key::A);
    bench.press(Key::Y);
    wait_until(|| bench.fake.lane_pause.is_reached(), "offload worker paused");

    assert!(bench.nav.system.is_moving(&bench.app), "busy offload marks System moving");
    let busy_stamp = bench.nav.system.limits.stamp(ui::pace::Stamp::default());
    assert_ne!(idle_stamp, busy_stamp, "busy offload updates stamp");
    let (busy_top, busy_bottom) = bench.screens();
    assert!(!busy_top.hints.iter().any(|item| item.keys.as_ref() == [Key::A]), "A hidden while offload runs");
    let Bottom::Menu(busy_menu) = busy_bottom.body else { panic!("expected detail menu") };
    let meadow = busy_menu.rows.rows.iter().find(|row| row.name == "Meadow Dash").unwrap();
    let pixel = busy_menu.rows.rows.iter().find(|row| row.name == "Pixel Quest").unwrap();
    assert!(!meadow.is_enabled && meadow.value == language::text(Label::JobBusy), "active row shows Busy");
    assert!(!pixel.is_enabled, "sibling row disabled while busy");
    bench.press(Key::A);
    assert!(matches!(bench.screens().1.body, Bottom::Menu(_)), "A ignored while busy");

    // Direct duplicate spawn refuses with AlreadyRunning.
    bench.nav.system.limits.offload.spawn(
        &bench.app,
        ConfirmState {
            title_id: SAFE_ID_A,
            media: Media::Sd,
            size: 4096,
            name: "Pixel Quest".into(),
            rom_path: SNES_ROM.into(),
            core: Some("snes9x2010".into()),
        },
    );
    let raised = bench.app.refusals.take_toast().expect("AlreadyRunning toast");
    assert!(
        raised.values[0].eq_ignore_ascii_case(&language::cause(&Failure::AlreadyRunning.into())),
        "{:?}",
        raised.values
    );

    // Release paused worker and harvest completion.
    drop(held);
    wait_until(
        || {
            bench.screens();
            !bench.nav.system.limits.is_busy()
        },
        "paused offload finished",
    );
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    assert!(!bench.nav.system.is_moving(&bench.app), "idle Limits stops moving");
    assert_eq!(*bench.fake.deleted.locked(), [SAFE_ID_B]);

    // Leaving the System tab closes any open confirmation notice.
    move_to_row(&mut bench, "Pixel Quest");
    bench.press(Key::A);
    assert!(matches!(bench.screens().1.body, Bottom::Notice(_)));
    bench.tap(Touch::Tab(Tab::Home));
    bench.tap(Touch::Tab(Tab::System));
    assert!(matches!(bench.screens().1.body, Bottom::Menu(_)), "leave() closed confirm modal");

    // Disappearing candidate on titles_stamp change clears confirm before Y.
    move_to_row(&mut bench, "Pixel Quest");
    bench.press(Key::A);
    assert!(matches!(bench.screens().1.body, Bottom::Notice(_)));
    bench.fake.host.delete_title(SAFE_ID_A, Media::Sd).unwrap();
    plat.sync_listing();
    bench.press(Key::Y);
    assert!(matches!(bench.screens().1.body, Bottom::Menu(_)), "stale confirm cleared safely");
    assert_eq!(*bench.fake.deleted.locked(), [SAFE_ID_B], "stale Y never triggers uninstall");
}

#[test]
fn delete_failure_surfaces_refusal_toast_and_keeps_rom_and_prefs_intact() {
    let (mut bench, plat) = live_bench("limits_delete_fail");
    plat.fail_delete.store(true, Ordering::Release);
    plat.seed(&[rom_icon(SAFE_ID_A, "Pixel Quest", SNES_ROM, "snes9x2010")]);
    open_limits(&mut bench);

    bench.press(Key::A);
    assert!(matches!(bench.screens().1.body, Bottom::Notice(_)));
    bench.press(Key::Y);
    wait_until(
        || {
            bench.screens();
            !bench.nav.system.limits.is_busy()
        },
        "failed offload harvested",
    );

    assert_eq!(*bench.fake.deleted.locked(), [SAFE_ID_A]);
    assert!(bench.app.refusals.take_toast().is_some(), "failure raises refusal toast");
    assert_eq!(bench.app.sd.read_all(SNES_ROM).unwrap(), b"rom-payload");
    assert!(bench.app.emu_prefs.current().game(SNES_ROM).is_none());
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("expected detail menu") };
    assert!(menu.rows.rows.iter().any(|row| row.name == "Pixel Quest"));
}
