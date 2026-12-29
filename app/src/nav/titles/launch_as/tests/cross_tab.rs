//! Cross-tab integration tests between Settings Games and Titles Launch as.

use server::card;
use server::emu::StandaloneEmu;
use server::emu::prefs::{self, LaunchTarget, PREFS_FILE, SystemOverride};
use server::lock::LockExt;
use server::platform::{Media, Power};
use server::retroarch::{self, Core};
use server::titles::kept::Build;
use ui::Label;
use ui::model::{Bottom, Key, SettingHelp, Tab, Top, Touch};

use super::{GB_ROM, SNES_ROM, menu_rows, put, title_with_id};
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
