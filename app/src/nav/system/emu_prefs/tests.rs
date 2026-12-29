use server::card;
use server::emu::prefs::{self, LaunchTarget, PREFS_FILE, Prefs, SystemOverride};
use server::emu::{GlobalDefault, StandaloneEmu};
use ui::model::Tab;

use crate::nav::tests::on;
use crate::tests::Bench;
use crate::whole::FsExt;

#[test]
fn refused_save_does_not_storm_ticks_and_retries_on_edit_or_flush() {
    let mut bench = on("emu_prefs_refusal", Tab::Home);
    let part = card::part_path(PREFS_FILE);
    bench.app.sd.mkdirs(&part).unwrap();
    let before = bench.app.state.log_len();

    let mut edited = Prefs::default();
    edited.global = GlobalDefault::RomFolder;
    bench.app.emu_prefs.apply(&bench.app, edited);
    let after_apply = bench.app.state.log_len();
    assert_eq!(after_apply - before, 1, "initial refusal logs once");

    // Ticks must not retry refused saves or spam the log.
    for _ in 0..5 {
        bench.app.tick(false);
    }
    assert_eq!(bench.app.state.log_len(), after_apply);

    // A later edit retries once, then ticks stay quiet again.
    bench.app.emu_prefs.update(&bench.app, |prefs| prefs.global = GlobalDefault::SharedCoreIcon);
    let after_edit = bench.app.state.log_len();
    assert_eq!(after_edit - after_apply, 1, "next edit retries once");
    for _ in 0..3 {
        bench.app.tick(false);
    }
    assert_eq!(bench.app.state.log_len(), after_edit);

    // Clearing the blocker lets shutdown flush save the latest value.
    bench.app.sd.remove_dir(&part).unwrap();
    bench.app.emu_prefs.flush(bench.app.sd.as_ref(), &bench.app.state);
    assert_eq!(bench.app.state.log_len(), after_edit);
    let saved = Prefs::parse(&String::from_utf8(bench.app.sd.read_all(PREFS_FILE).unwrap()).unwrap());
    assert_eq!(saved.global, GlobalDefault::SharedCoreIcon);
}

#[test]
fn unreadable_emu_ini_logs_its_own_path_and_keeps_file_untouched() {
    let bench = on("emu_prefs_unreadable", Tab::Home);
    bench.app.sd.mkdirs("/3ds/kgb").unwrap();
    bench.app.sd.write_all(PREFS_FILE, &[0xFF, 0xFE, 0x00]).unwrap();

    let reloaded = Bench::on(bench.app.sd.clone());
    let locale = ui::Language::DEFAULT.locale();
    let lines: Vec<String> =
        reloaded.app.state.with_log_since(0, |all| all.lines.map(|line| line.text(locale)).collect());
    assert!(
        lines.iter().any(|line| line.contains(PREFS_FILE) && line.contains("READ")),
        "expected READ {PREFS_FILE} log entry, got {lines:?}"
    );
    assert!(
        !lines.iter().any(|line| line.contains("READ settings, file kept")),
        "must not misreport emu.ini as settings.ini: {lines:?}"
    );
    // Loading an unreadable file never overwrites it on startup.
    assert_eq!(reloaded.app.sd.read_all(PREFS_FILE).unwrap(), vec![0xFF, 0xFE, 0x00]);
}

#[test]
fn merge_game_reconciles_concurrent_settings_edits_on_memory_and_disk() {
    let bench = on("emu_prefs_merge_race", Tab::Home);
    let sync = bench.app.emu_prefs.sync_handle();
    let rom = "/roms/gb/Starlight Harbor.gb";
    let target = LaunchTarget::Standalone(StandaloneEmu::GameYob);

    // Worker writes game override before Settings saves over disk.
    let turn_before = sync.save_turn();
    let disk_written = prefs::set_game(bench.app.sd.as_ref(), rom, target.clone()).unwrap();
    bench.app.emu_prefs.update(&bench.app, |live| {
        live.global = GlobalDefault::RomFolder;
        live.set_system("snes", SystemOverride::Concrete(LaunchTarget::Standalone(StandaloneEmu::Snes9x3ds)));
    });
    assert!(prefs::load(bench.app.sd.as_ref()).unwrap().game(rom).is_none());

    // Merging restores the game override alongside Settings edits.
    let stamp_before = bench.app.emu_prefs.stamp();
    sync.merge_game(bench.app.sd.as_ref(), &bench.app.state, rom, target.clone(), &disk_written, turn_before);
    assert!(bench.app.emu_prefs.stamp() > stamp_before);

    let live = bench.app.emu_prefs.current();
    assert_eq!(live.global, GlobalDefault::RomFolder);
    assert_eq!(live.system("snes"), SystemOverride::Concrete(LaunchTarget::Standalone(StandaloneEmu::Snes9x3ds)));
    assert_eq!(live.game(rom), Some(&target));
    assert_eq!(prefs::load(bench.app.sd.as_ref()).unwrap(), live);

    // Settings toggled away and back while worker wrote another game.
    let rom2 = "/roms/snes/Lantern Quest.sfc";
    let target2 = LaunchTarget::RomFolder { core: Some("snes9x2005".into()) };
    let turn_aba = sync.save_turn();
    let disk_aba = prefs::set_game(bench.app.sd.as_ref(), rom2, target2.clone()).unwrap();
    bench.app.emu_prefs.update(&bench.app, |live| live.global = GlobalDefault::SharedCoreIcon);
    bench.app.emu_prefs.update(&bench.app, |live| live.global = GlobalDefault::RomFolder);
    assert!(prefs::load(bench.app.sd.as_ref()).unwrap().game(rom2).is_none());

    sync.merge_game(bench.app.sd.as_ref(), &bench.app.state, rom2, target2.clone(), &disk_aba, turn_aba);
    let live2 = bench.app.emu_prefs.current();
    assert_eq!(live2.game(rom), Some(&target));
    assert_eq!(live2.game(rom2), Some(&target2));
    assert_eq!(prefs::load(bench.app.sd.as_ref()).unwrap(), live2);
}

#[test]
fn work_guard_holds_app_settling_until_dropped() {
    let mut bench = on("emu_prefs_work_guard", Tab::Home);
    bench.app.should_serve = false;
    assert!(bench.app.emu_prefs.is_free());
    assert!(!bench.app.is_at_work() && !bench.app.is_settling());

    let sync = bench.app.emu_prefs.sync_handle();
    let first = sync.begin_work();
    let second = sync.begin_work();
    assert!(!bench.app.emu_prefs.is_free());
    assert!(bench.app.is_at_work() && bench.app.is_settling());

    drop(first);
    assert!(!bench.app.emu_prefs.is_free());
    assert!(bench.app.is_at_work() && bench.app.is_settling());

    drop(second);
    assert!(bench.app.emu_prefs.is_free());
    assert!(!bench.app.is_at_work() && !bench.app.is_settling());
}
