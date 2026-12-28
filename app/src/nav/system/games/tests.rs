use std::sync::atomic::Ordering;

use server::emu::prefs::{LaunchTarget, PREFS_FILE, Prefs, SystemOverride};
use server::emu::{GlobalDefault, StandaloneEmu};
use server::platform::Media;
use ui::Label;
use ui::model::{Bottom, Key, MenuRow, SettingHelp, Tab, Top, Touch};

use crate::language;
use crate::nav::tests::on;
use crate::tests::{Bench, answered, wait_until};
use crate::whole::FsExt;

fn open_settings(bench: &mut Bench) {
    bench.tap(Touch::Tab(Tab::System));
    bench.press(Key::Down);
    bench.press(Key::A);
}

fn current_card(bench: &mut Bench) -> SettingHelp {
    let (top, _) = bench.screens();
    let Top::Setting(help) = top.body else { panic!("expected SettingHelp top card") };
    help
}

fn current_menu(bench: &mut Bench) -> ui::model::Menu {
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("expected Bottom::Menu") };
    menu
}

fn go_to_row(bench: &mut Bench, label: Label) {
    let target = language::text(label);
    for _ in 0..80 {
        if current_card(bench).name == target {
            return;
        }
        bench.press(Key::Down);
    }
    panic!("row `{target}` not found");
}

fn current_row(bench: &mut Bench) -> MenuRow {
    let menu = current_menu(bench);
    let cursor = menu.rows.cursor.expect("menu cursor");
    menu.rows.rows[cursor].clone()
}

fn pick_option(bench: &mut Bench, label: &str) {
    bench.press(Key::A);
    for _ in 0..20 {
        let menu = current_menu(bench);
        let picker = menu.picker.expect("picker open");
        if picker.options.get(picker.cursor).is_some_and(|option| option == label) {
            bench.press(Key::A);
            return;
        }
        bench.press(Key::Down);
    }
    panic!("picker option `{label}` not found");
}

fn open_games(bench: &mut Bench) {
    open_settings(bench);
    go_to_row(bench, Label::SettingGamesSystems);
    bench.press(Key::A);
}

#[test]
fn old_3ds_shows_hardware_defaults_and_marks_unsupported_systems() {
    let mut bench = Bench::old_3ds("games_old_3ds", &answered());
    open_games(&mut bench);

    go_to_row(&mut bench, Label::EmuSysSnes);
    assert_eq!(current_row(&mut bench).value, "Snes9x for 3DS (Auto)");
    let snes = current_card(&mut bench);
    assert_eq!(snes.preview, "Snes9x for 3DS (Auto)");
    assert!(snes.note.as_deref().unwrap_or("").contains("Full speed on Old 3DS, Softcore RetroAchievements."));

    go_to_row(&mut bench, Label::EmuSysPce);
    assert_eq!(current_row(&mut bench).value, "TemperPCE (Auto)");

    go_to_row(&mut bench, Label::EmuSysVb);
    assert_eq!(current_row(&mut bench).value, "Red Viper (Auto)");

    go_to_row(&mut bench, Label::EmuSysNes);
    assert_eq!(current_row(&mut bench).value, "QuickNES (Auto)");

    go_to_row(&mut bench, Label::EmuSysMd);
    assert_eq!(current_row(&mut bench).value, "Picodrive (Auto)");

    for unsupported in [Label::EmuSysPsx, Label::EmuSysN64, Label::EmuSysArcade] {
        go_to_row(&mut bench, unsupported);
        let row = current_row(&mut bench);
        assert!(!row.is_enabled, "{unsupported:?} must be disabled on Old 3DS");
        assert_eq!(row.value, language::text(Label::EmuNoteUnsupportedOld));
        let card = current_card(&mut bench);
        assert_eq!(card.needs.as_deref(), Some(language::text(Label::SettingNew3ds)));
        assert!(card.note.as_deref().unwrap_or("").contains("Unsupported on Old 3DS"));
    }
}

#[test]
fn new_3ds_shows_retroarch_snes_and_enables_ps1_n64_arcade() {
    let mut bench = on("games_new_3ds", Tab::Home);
    open_games(&mut bench);

    go_to_row(&mut bench, Label::EmuSysSnes);
    assert_eq!(current_row(&mut bench).value, "Snes9x 2010 (Auto)");
    let snes = current_card(&mut bench);
    assert_eq!(snes.preview, "Snes9x 2010 (Auto)");
    assert!(snes.note.as_deref().unwrap_or("").contains("Hardcore RetroAchievements."));

    go_to_row(&mut bench, Label::EmuSysPce);
    assert_eq!(current_row(&mut bench).value, "Beetle PCE (Auto)");

    go_to_row(&mut bench, Label::EmuSysVb);
    assert_eq!(current_row(&mut bench).value, "Red Viper (Auto)");

    for (label, expected) in [
        (Label::EmuSysPsx, "PCSX-ReARMed (Auto)"),
        (Label::EmuSysN64, "DaedalusX64 (Auto)"),
        (Label::EmuSysArcade, "FBNeo (Auto)"),
    ] {
        go_to_row(&mut bench, label);
        let row = current_row(&mut bench);
        assert!(row.is_enabled, "{label:?} must be enabled on New 3DS");
        assert_eq!(row.value, expected);
    }
}

#[test]
fn standalone_detection_shows_installed_status_only_when_titles_are_read() {
    let mut bench = Bench::old_3ds("games_detect", &answered());
    open_games(&mut bench);

    // Before titles are read, never mark standalones missing.
    go_to_row(&mut bench, Label::EmuSysSnes);
    let unread_note = current_card(&mut bench).note.unwrap_or_default();
    assert!(!unread_note.contains("not installed"), "{unread_note}");
    bench.press(Key::A);
    let picker = current_menu(&mut bench).picker.expect("picker open");
    let emu_idx = picker.options.iter().position(|option| option == "Snes9x for 3DS").unwrap();
    assert_eq!(picker.samples.get(emu_idx).and_then(Option::as_deref), None);
    bench.press(Key::B);

    // After reading titles, show exact detected standalone emulators.
    bench.list_titles([StandaloneEmu::Snes9x3ds.title_ids()[0], StandaloneEmu::RedViper.title_ids()[0]], Media::Sd);
    go_to_row(&mut bench, Label::EmuSysSnes);
    let snes_note = current_card(&mut bench).note.unwrap_or_default();
    assert!(snes_note.contains("Snes9x for 3DS is installed."), "{snes_note}");
    bench.press(Key::A);
    let picker = current_menu(&mut bench).picker.expect("picker open");
    let emu_idx = picker.options.iter().position(|option| option == "Snes9x for 3DS").unwrap();
    assert_eq!(picker.samples[emu_idx].as_deref(), Some("Installed"));
    bench.press(Key::B);

    go_to_row(&mut bench, Label::EmuSysPce);
    let pce_note = current_card(&mut bench).note.unwrap_or_default();
    assert!(pce_note.contains("TemperPCE is not installed."), "{pce_note}");
    bench.press(Key::A);
    let picker = current_menu(&mut bench).picker.expect("picker open");
    let pce_idx = picker.options.iter().position(|option| option == "TemperPCE").unwrap();
    assert_eq!(picker.samples[pce_idx].as_deref(), Some("Not installed"));
    bench.press(Key::B);

    // Back in Settings, Per-system defaults summarizes detected standalones.
    bench.press(Key::B);
    let summary = current_card(&mut bench).note.unwrap_or_default();
    assert!(summary.contains("Red Viper") && summary.contains("Snes9x for 3DS"), "{summary}");
}

#[test]
fn edits_undo_and_persist_off_thread_to_emu_ini_and_reload() {
    let mut bench = on("games_persist", Tab::Home);
    open_settings(&mut bench);
    go_to_row(&mut bench, Label::SettingGamesDefaultMode);
    pick_option(&mut bench, language::text(Label::EmuModeRomFolders));
    assert_eq!(current_row(&mut bench).value, language::text(Label::EmuModeRomFoldersRow));

    // X discards draft edits without writing emu.ini.
    bench.press(Key::X);
    assert!(bench.app.sd.stat(PREFS_FILE).is_err());
    assert_eq!(bench.app.emu_prefs.current().global, GlobalDefault::HomeIcon);

    // Edit Default mode and per-system overrides, then save on B.
    bench.press(Key::A);
    go_to_row(&mut bench, Label::SettingGamesDefaultMode);
    pick_option(&mut bench, language::text(Label::EmuModeSharedCore));
    go_to_row(&mut bench, Label::SettingGamesSystems);
    bench.press(Key::A);

    go_to_row(&mut bench, Label::EmuSysSnes);
    pick_option(&mut bench, "Snes9x 2005");
    go_to_row(&mut bench, Label::EmuSysGbGbc);
    pick_option(&mut bench, language::text(Label::EmuAppGameyob));

    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    bench.press(Key::B);
    bench.press(Key::B);
    wait_until(|| bench.app.sd.stat(PREFS_FILE).is_ok(), "emu.ini saved off-thread");
    bench.fake.workers.settle_lanes(&bench.fake.lane_pause);

    let text = String::from_utf8(bench.app.sd.read_all(PREFS_FILE).unwrap()).unwrap();
    let parsed = Prefs::parse(&text);
    assert_eq!(parsed.global, GlobalDefault::SharedCoreIcon);
    assert_eq!(
        parsed.system("snes"),
        SystemOverride::Concrete(LaunchTarget::SharedCoreIcon { core: Some("snes9x2005".into()) })
    );
    assert_eq!(parsed.system("gb"), SystemOverride::Concrete(LaunchTarget::Standalone(StandaloneEmu::GameYob)));
    assert_eq!(parsed.system("gbc"), SystemOverride::Concrete(LaunchTarget::Standalone(StandaloneEmu::GameYob)));

    // Reloading on the same SD card restores the saved preferences.
    let reloaded = Bench::on(bench.app.sd.clone());
    assert_eq!(reloaded.app.emu_prefs.current(), parsed);
}
