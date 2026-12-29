//! Cross-tab integration tests between Settings Games and Titles Launch as.

use server::card;
use server::emu::prefs::{self, LaunchTarget, PREFS_FILE, Prefs, SystemOverride};
use server::emu::{ConsoleModel, StandaloneEmu};
use server::lock::LockExt;
use server::platform::{Media, Power};
use server::retroarch::{self, Core, System};
use server::titles::kept::Build;
use ui::Label;
use ui::model::{Bottom, Key, SettingHelp, Tab, Top, Touch};

use super::super::options::{EmulatedRow, mode_label, options_for};
use super::{GB_ROM, MD_ROM, SNES_ROM, menu_rows, put, title_with_id};
use crate::language;
use crate::nav::tests::{confirm, prompt, words};
use crate::nav::titles::launch::tests::{Shelf, pick};
use crate::platform::Platform;
use crate::tests::{Bench, Fake, answered, wait_until};
use crate::whole::FsExt;

fn open_settings_games(bench: &mut Bench) {
    bench.tap(Touch::Tab(Tab::System));
    let settings_label = language::text(Label::MenuSettings);
    for _ in 0..10 {
        let (_, bottom) = bench.screens();
        let Bottom::Menu(menu) = bottom.body else { panic!("expected System menu") };
        if let Some(at) = menu.rows.rows.iter().position(|row| row.name == settings_label) {
            bench.tap(Touch::Row(at));
            if !matches!(bench.screens().0.body, Top::Setting(_)) {
                bench.press(Key::A);
            }
            break;
        }
        bench.press(Key::Down);
    }
    let target = language::text(Label::SettingGamesSystems);
    for _ in 0..80 {
        let (top, _) = bench.screens();
        if matches!(&top.body, Top::Setting(SettingHelp { name, .. }) if name == target) {
            bench.press(Key::A);
            return;
        }
        bench.press(Key::Down);
    }
    panic!("Per-system defaults row not found");
}

fn go_to_games_row(bench: &mut Bench, label: Label) {
    let target = language::text(label);
    for _ in 0..40 {
        let (top, _) = bench.screens();
        if matches!(&top.body, Top::Setting(SettingHelp { name, .. }) if name == target) {
            return;
        }
        bench.press(Key::Down);
    }
    panic!("Games row `{target}` not found");
}

fn pick_games_option(bench: &mut Bench, label: &str) {
    bench.press(Key::A);
    for _ in 0..20 {
        let (_, bottom) = bench.screens();
        let Bottom::Menu(menu) = bottom.body else { panic!("expected menu") };
        let picker = menu.picker.expect("picker open");
        if picker.options.get(picker.cursor).is_some_and(|option| option == label) {
            bench.press(Key::A);
            return;
        }
        bench.press(Key::Down);
    }
    panic!("Games option `{label}` not found");
}

#[test]
fn settings_games_change_updates_titles_launch_as_and_launch_immediately() {
    let gambatte = Core::by_key("gambatte").unwrap();
    let gearboy = Core::by_key("gearboy").unwrap();
    let gameyob_id = StandaloneEmu::GameYob.title_ids()[0];
    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    fake.host.add_title(title_with_id(gambatte.title_id(), gambatte.product));
    fake.host.add_title(title_with_id(gearboy.title_id(), gearboy.product));
    fake.host.add_title(title_with_id(gameyob_id, "CTR-P-GYOB"));

    let mut bench = Bench::on_console("cross-settings-to-titles", &answered(), fake);
    put(bench.app.sd.as_ref(), GB_ROM, b"GB");
    let builds = vec![
        Build { id: gambatte.title_id(), media: Media::Sd, version: 0, size: 4096 },
        Build { id: gearboy.title_id(), media: Media::Sd, version: 0, size: 4096 },
        Build { id: gameyob_id, media: Media::Sd, version: 0, size: 4096 },
    ];
    bench.fake.listing().list(&Shelf(builds), None).unwrap();

    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(4));
    bench.screens();
    pick(&mut bench, "Starlight Harbor");
    bench.press(Key::A);
    assert_eq!(menu_rows(&bench)[1].value, "ROM folder (Gambatte)");
    bench.press(Key::B);

    // Change GB / GBC default in Settings to GameYob.
    open_settings_games(&mut bench);
    go_to_games_row(&mut bench, Label::EmuSysGbGbc);
    pick_games_option(&mut bench, "GameYob");
    bench.press(Key::B);
    bench.press(Key::B);

    // Titles must show GameYob immediately without rescanning SD.
    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens();
    bench.press(Key::A);
    assert_eq!(menu_rows(&bench)[1].value, "GameYob");
    bench.tap(Touch::Row(1));
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("expected picker") };
    let picker = menu.picker.expect("picker open");
    let gy_idx = picker.options.iter().position(|opt| opt == "GameYob").unwrap();
    assert_eq!(picker.selected, Some(gy_idx));
    assert_eq!(picker.default, Some(gy_idx));
    bench.press(Key::B);

    // Launch must immediately target GameYob.
    bench.tap(Touch::Row(0));
    let (title, name, _) = words(&prompt(&mut bench));
    assert_eq!((title.as_str(), name.as_str()), ("Launch?", "Starlight Harbor"));
    confirm(&mut bench);
    assert_eq!(*bench.fake.host.power.locked(), [Power::Launch(gameyob_id, Media::Sd)]);
    bench.fake.host.power.locked().clear();

    // Even when emu.ini disk writes fail, Launch follows live memory.
    let part = card::part_path(PREFS_FILE);
    bench.app.sd.mkdirs(&part).unwrap();
    open_settings_games(&mut bench);
    go_to_games_row(&mut bench, Label::EmuSysGbGbc);
    pick_games_option(&mut bench, "Gearboy");
    bench.press(Key::B);
    bench.press(Key::B);

    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens();
    bench.press(Key::A);
    assert_eq!(menu_rows(&bench)[1].value, "ROM folder (Gearboy)");
    bench.tap(Touch::Row(0));
    assert_eq!(words(&prompt(&mut bench)).2, [format!("Closes KGB; RetroArch starts it with {}", gearboy.name)]);
    confirm(&mut bench);
    let expected =
        Power::LaunchWith(gearboy.title_id(), Media::Sd, std::sync::Arc::new(retroarch::handoff(GB_ROM).unwrap()));
    assert_eq!(*bench.fake.host.power.locked(), [expected]);
    bench.app.sd.remove_dir(&part).unwrap();
}

#[test]
fn titles_launch_as_updates_emu_prefs_and_survives_settings_games_edit() {
    let gameyob_id = StandaloneEmu::GameYob.title_ids()[0];
    let snes9x_id = StandaloneEmu::Snes9x3ds.title_ids()[0];
    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    fake.host.add_title(title_with_id(gameyob_id, "CTR-P-GYOB"));
    fake.host.add_title(title_with_id(snes9x_id, "CTR-P-SNSX"));

    let mut bench = Bench::on_console("cross-titles-to-settings", &answered(), fake);
    put(bench.app.sd.as_ref(), GB_ROM, b"GB");
    put(bench.app.sd.as_ref(), SNES_ROM, b"SNES");
    let builds = vec![
        Build { id: gameyob_id, media: Media::Sd, version: 0, size: 4096 },
        Build { id: snes9x_id, media: Media::Sd, version: 0, size: 4096 },
    ];
    bench.fake.listing().list(&Shelf(builds), None).unwrap();

    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(4));
    bench.screens();
    pick(&mut bench, "Starlight Harbor");
    bench.press(Key::A);

    let stamp_before = bench.app.emu_prefs.stamp();
    bench.tap(Touch::Row(1));
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("expected picker") };
    let gy_idx = menu.picker.unwrap().options.iter().position(|opt| opt == "GameYob").unwrap();
    bench.tap(Touch::Row(gy_idx));
    wait_until(
        || {
            bench.screens();
            bench.nav.titles.is_launch_as_idle()
        },
        "launch as finished",
    );

    assert!(bench.app.emu_prefs.stamp() > stamp_before, "Launch as must bump emu_prefs stamp");
    assert_eq!(bench.app.emu_prefs.current().game(GB_ROM), Some(&LaunchTarget::Standalone(StandaloneEmu::GameYob)));

    // Edit Super NES in Settings and verify both persist.
    open_settings_games(&mut bench);
    go_to_games_row(&mut bench, Label::EmuSysSnes);
    pick_games_option(&mut bench, "Snes9x for 3DS");
    bench.press(Key::B);
    bench.press(Key::B);
    wait_until(
        || {
            bench.app.tick(false);
            bench.app.emu_prefs.is_free()
        },
        "emu_prefs saved",
    );

    let live = bench.app.emu_prefs.current();
    assert_eq!(live.game(GB_ROM), Some(&LaunchTarget::Standalone(StandaloneEmu::GameYob)));
    assert_eq!(live.system("snes"), SystemOverride::Concrete(LaunchTarget::Standalone(StandaloneEmu::Snes9x3ds)));
    let disk = prefs::load(bench.app.sd.as_ref()).unwrap();
    assert_eq!(disk, live);

    // Back in Titles, Starlight Harbor still shows GameYob.
    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens();
    bench.press(Key::A);
    assert_eq!(menu_rows(&bench)[1].value, "GameYob");
}

#[test]
fn settings_games_draft_preserves_concurrent_launch_as_override() {
    let gameyob_id = StandaloneEmu::GameYob.title_ids()[0];
    let snes9x_id = StandaloneEmu::Snes9x3ds.title_ids()[0];
    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    fake.host.add_title(title_with_id(gameyob_id, "CTR-P-GYOB"));
    fake.host.add_title(title_with_id(snes9x_id, "CTR-P-SNSX"));

    let mut bench = Bench::on_console("cross-concurrent-draft", &answered(), fake);
    put(bench.app.sd.as_ref(), GB_ROM, b"GB");
    put(bench.app.sd.as_ref(), SNES_ROM, b"SNES");
    let builds = vec![
        Build { id: gameyob_id, media: Media::Sd, version: 0, size: 4096 },
        Build { id: snes9x_id, media: Media::Sd, version: 0, size: 4096 },
    ];
    bench.fake.listing().list(&Shelf(builds), None).unwrap();

    // Open Settings Games and edit Super NES without applying.
    open_settings_games(&mut bench);
    go_to_games_row(&mut bench, Label::EmuSysSnes);
    pick_games_option(&mut bench, "Snes9x for 3DS");

    // Launch as saves while the Settings draft stays open.
    bench.nav.titles.spawn_save_pref(&bench.app, GB_ROM.into(), LaunchTarget::Standalone(StandaloneEmu::GameYob));
    wait_until(
        || {
            bench.nav.titles.prepare_launch_as(&bench.app);
            bench.nav.titles.is_launch_as_idle()
        },
        "launch as pref saved",
    );
    bench.screens();

    // Now apply the Settings > Games draft.
    bench.press(Key::B);
    bench.press(Key::B);
    wait_until(
        || {
            bench.app.tick(false);
            bench.app.emu_prefs.is_free()
        },
        "settings games applied",
    );

    let live = bench.app.emu_prefs.current();
    assert_eq!(live.game(GB_ROM), Some(&LaunchTarget::Standalone(StandaloneEmu::GameYob)));
    assert_eq!(live.system("snes"), SystemOverride::Concrete(LaunchTarget::Standalone(StandaloneEmu::Snes9x3ds)));
    let disk = prefs::load(bench.app.sd.as_ref()).unwrap();
    assert_eq!(disk, live);
}

#[test]
fn settings_games_and_launch_as_agree_on_old_3ds_snes_and_picodrive_eligibility() {
    let pico_id = StandaloneEmu::PicoDrive3ds.title_ids()[0];
    let pico = title_with_id(pico_id, "CTR-P-PICO");

    // Old 3DS SNES: both Settings and Launch as hide snes9x2005_plus.
    let mut old_bench = Bench::old_3ds("cross-picker-parity", &answered());
    old_bench.list_titles([pico_id], Media::Sd);
    open_settings_games(&mut old_bench);
    go_to_games_row(&mut old_bench, Label::EmuSysSnes);
    old_bench.press(Key::A);
    let Bottom::Menu(menu) = old_bench.screens().1.body else { panic!("expected SNES picker") };
    let settings_snes = menu.picker.expect("picker open").options;
    assert!(!settings_snes.iter().any(|opt| opt == "Snes9x 2010" || opt == "Snes9x 2005+"), "{settings_snes:?}");
    assert!(settings_snes.iter().any(|opt| opt == "Snes9x 2005"));
    old_bench.press(Key::B);

    let snes_row =
        EmulatedRow { rom_path: SNES_ROM.into(), name: "Lantern".into(), system: System::Snes, wrapper: None };
    let la_snes = options_for(&snes_row, &[], &Prefs::default(), ConsoleModel::Old3ds).unwrap();
    let la_snes_labels: Vec<String> = la_snes.targets.iter().map(|target| mode_label(target, System::Snes)).collect();
    assert!(
        !la_snes_labels.iter().any(|opt| opt.contains("Snes9x 2010") || opt.contains("Snes9x 2005+")),
        "{la_snes_labels:?}"
    );
    assert!(la_snes_labels.iter().any(|opt| opt == "HOME icon (Snes9x 2005)"));

    // Mega Drive offers PicoDrive3ds; SMS and Game Gear do not.
    go_to_games_row(&mut old_bench, Label::EmuSysMd);
    old_bench.press(Key::A);
    let Bottom::Menu(md_menu) = old_bench.screens().1.body else { panic!("expected MD picker") };
    let md_opts = md_menu.picker.expect("MD picker open").options;
    let pico_name = language::text(Label::EmuAppPicodrive3ds);
    assert!(md_opts.iter().any(|opt| opt == pico_name), "{md_opts:?}");
    old_bench.press(Key::B);

    let sms_gg_name =
        language::fill(Label::EmuSysPair, &[language::text(Label::SystemSms), language::text(Label::FormGg)]);
    for _ in 0..20 {
        let (top, _) = old_bench.screens();
        if matches!(&top.body, Top::Setting(SettingHelp { name, .. }) if name == &sms_gg_name) {
            break;
        }
        old_bench.press(Key::Down);
    }
    old_bench.press(Key::A);
    let Bottom::Menu(sms_menu) = old_bench.screens().1.body else { panic!("expected SMS/GG picker") };
    let sms_opts = sms_menu.picker.expect("SMS/GG picker open").options;
    assert!(!sms_opts.iter().any(|opt| opt == pico_name), "{sms_opts:?}");
    old_bench.press(Key::B);

    let md_row = EmulatedRow { rom_path: MD_ROM.into(), name: "Comet".into(), system: System::Md, wrapper: None };
    let sms_row = EmulatedRow {
        rom_path: "/roms/sms/Harbor.sms".into(),
        name: "Harbor".into(),
        system: System::Sms,
        wrapper: None,
    };
    let gg_row = EmulatedRow {
        rom_path: "/roms/gg/Lantern.gg".into(),
        name: "Lantern".into(),
        system: System::Gg,
        wrapper: None,
    };
    let titles = std::slice::from_ref(&pico);
    let la_md = options_for(&md_row, titles, &Prefs::default(), ConsoleModel::Old3ds).unwrap();
    let la_sms = options_for(&sms_row, titles, &Prefs::default(), ConsoleModel::Old3ds).unwrap();
    let la_gg = options_for(&gg_row, titles, &Prefs::default(), ConsoleModel::Old3ds).unwrap();
    let sa_pico = LaunchTarget::Standalone(StandaloneEmu::PicoDrive3ds);
    assert!(la_md.targets.contains(&sa_pico), "MD must offer PicoDrive3ds");
    assert!(!la_sms.targets.contains(&sa_pico), "SMS must match Settings and omit PicoDrive3ds");
    assert!(!la_gg.targets.contains(&sa_pico), "GG must not offer unsupported PicoDrive3ds");
}
