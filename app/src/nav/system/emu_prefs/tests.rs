use server::card;
use server::emu::GlobalDefault;
use server::emu::prefs::{PREFS_FILE, Prefs};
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
