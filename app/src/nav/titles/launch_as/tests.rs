//! Tests for Launch as picker, budget warning, and jobs.

mod cross_tab;
mod hardening;
mod sync;

use std::sync::Arc;

use server::config::View;
use server::emu::ConsoleModel;
use server::emu::StandaloneEmu;
use server::emu::prefs::{LaunchTarget, Prefs};
use server::failure::Failure;
use server::lock::LockExt;
use server::platform::{CoreInfo, CoreMode, Fs, Media, Runner, Starts, Title};
use server::retroarch::System;
use server::roms::{Rom, RomKind};
use server::state::{Finished, JobEnd, Kind, Subject};
use server::titles::Family;
use server::titles::kept::Build;
use server::titles::rows::{News, Row as Listed};
use server::wrap::sync::jobs::{EMU_PREFS_PATH, load_prefs};
use ui::Label;
use ui::model::{Bottom, Key, MenuRow, Opens, Tab, Tone, Top, Touch};

use super::options::{EmulatedRow, mode_label, options_for, save_note};
use crate::language;
use crate::nav::titles::Built;
use crate::nav::titles::launch::tests::{Shelf, pick};
use crate::nav::{Frame, RowCursor};
use crate::platform::Platform;
use crate::tests::{Bench, Fake, answered, wait_until};
use crate::whole::FsExt;

const WRAPPER_ID: u64 = 0x0004_0000_0F12_3400;
const GB_ROM: &str = "/roms/gb/Starlight Harbor.gb";
const GB_SAVE: &str = "/retroarch/cores/savefiles/Gambatte/Starlight Harbor.srm";
const SNES_ROM: &str = "/roms/snes/Lantern Quest.sfc";
const MD_ROM: &str = "/roms/gen/Comet Drift.md";

fn put(sd: &dyn Fs, path: &str, bytes: &[u8]) {
    sd.mkdirs(server::paths::parent(path)).unwrap();
    sd.write_all(path, bytes).unwrap();
}

fn title_with_id(id: u64, product: &str) -> Title {
    Title { id, media: Some(Media::Sd), product: product.into(), size: 4096, ..Title::default() }
}

fn wrapper_family(id: u64, rom_path: &str, core: &str, is_there: bool) -> Family {
    let info = CoreInfo { key: core.into(), version: Some(1), mode: CoreMode::Own };
    let starts =
        Starts { path: rom_path.into(), is_there: Some(is_there), runner: Runner::Core(info), ..Starts::default() };
    let base = Title { id, media: Some(Media::Sd), size: 4096, starts: Some(Arc::new(starts)), ..Title::default() };
    Family { id, name: "Starlight Harbor".into(), base: Some(base), ..Family::default() }
}

fn bench_on_row(name: &str, row: Listed, titles: &[Title], is_new_3ds: bool) -> Bench {
    let mut fake = Fake::new();
    fake.is_new_3ds = is_new_3ds;
    let builds: Vec<Build> = titles
        .iter()
        .map(|title| Build { id: title.id, media: title.media.unwrap_or(Media::Sd), version: 0, size: title.size })
        .collect();
    for title in titles {
        fake.host.add_title(title.clone());
    }
    let mut bench = Bench::on_console(name, &answered(), fake);
    bench.fake.listing().list(&Shelf(builds), None).unwrap();
    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens();
    bench.nav.titles.shown = vec![row];
    bench.nav.titles.title = RowCursor::default();
    let (stamp, turn) = (bench.app.plat.titles_stamp(), bench.app.plat.titles_turn());
    let homebrew = bench.nav.titles.homebrew.readings();
    bench.nav.titles.built = Some(Built { stamp, turn, view: View::default(), homebrew, search: 0, has_added: false });
    bench.nav.titles.open_menu();
    bench
}

fn menu_rows(bench: &Bench) -> Vec<MenuRow> {
    let frame = Frame::new(&bench.app, &bench.view);
    let Bottom::Menu(menu) = bench.nav.titles.bottom(&frame) else { panic!("expected menu") };
    menu.rows.rows
}

#[test]
fn launch_as_shows_on_retro_roms_and_wrappers_and_hides_elsewhere() {
    let retro_rom =
        Listed::Rom { rom: Arc::new(Rom { kind: RomKind::Retro(System::Gb), path: GB_ROM.into(), ..Rom::default() }) };
    let on_rom = bench_on_row("la-vis-rom", retro_rom, &[], true);
    let rows = menu_rows(&on_rom);
    assert_eq!(rows[1].name, language::string(Label::TitleLaunchAs));
    assert_eq!(rows[1].opens, Opens::List);
    assert_eq!(rows[1].value, "ROM folder (Gambatte)");

    let wrapped =
        Listed::Title { family: Arc::new(wrapper_family(WRAPPER_ID, GB_ROM, "gambatte", true)), news: News::default() };
    let on_wrap = bench_on_row("la-vis-wrap", wrapped, &[], true);
    let rows = menu_rows(&on_wrap);
    assert_eq!(rows[1].name, language::string(Label::TitleLaunchAs));
    assert_eq!(rows[1].value, "HOME icon (Gambatte)");

    // Missing ROM hides Launch as so Game file handles removal.
    let gone = Listed::Title {
        family: Arc::new(wrapper_family(WRAPPER_ID, GB_ROM, "gambatte", false)),
        news: News::default(),
    };
    let on_gone = bench_on_row("la-vis-gone", gone, &[], true);
    assert!(!menu_rows(&on_gone).iter().any(|row| row.name == language::string(Label::TitleLaunchAs)));

    // Bundled Red Viper icon has no SD ROM path.
    let bundled = Starts { runner: Runner::RedViper, ..Starts::default() };
    let vb = Title { id: WRAPPER_ID, media: Some(Media::Sd), starts: Some(Arc::new(bundled)), ..Title::default() };
    let vb_row = Listed::Title {
        family: Arc::new(Family { id: WRAPPER_ID, name: "Star Volley".into(), base: Some(vb), ..Family::default() }),
        news: News::default(),
    };
    let on_vb = bench_on_row("la-vis-vb", vb_row, &[], true);
    assert!(!menu_rows(&on_vb).iter().any(|row| row.name == language::string(Label::TitleLaunchAs)));

    // Native 3DS game and DS ROM never show Launch as.
    let native = Listed::Title {
        family: Arc::new(Family {
            id: 0x0004_0000_0012_6300,
            name: "Harbor".into(),
            base: Some(title_with_id(0x0004_0000_0012_6300, "CTR-P-HARB")),
            ..Family::default()
        }),
        news: News::default(),
    };
    let on_native = bench_on_row("la-vis-3ds", native, &[], true);
    assert!(!menu_rows(&on_native).iter().any(|row| row.name == language::string(Label::TitleLaunchAs)));
}

#[test]
fn picker_lists_concrete_hardware_valid_options_and_save_notes() {
    let snes =
        EmulatedRow { rom_path: SNES_ROM.into(), name: "Lantern Quest".into(), system: System::Snes, wrapper: None };
    let snes9x = title_with_id(StandaloneEmu::Snes9x3ds.title_ids()[0], "CTR-P-SNSX");
    let prefs = Prefs::default();

    // New 3DS includes Snes9x 2010 and detected Snes9x for 3DS.
    let n3ds = options_for(&snes, std::slice::from_ref(&snes9x), &prefs, ConsoleModel::New3ds).unwrap();
    let labels: Vec<String> = n3ds.targets.iter().map(|target| mode_label(target, System::Snes)).collect();
    assert!(labels.iter().any(|item| item == "HOME icon (Snes9x 2010)"));
    assert!(labels.iter().any(|item| item == "ROM folder (Snes9x 2010)"));
    assert!(labels.iter().any(|item| item == "Snes9x for 3DS"));
    assert!(!labels.iter().any(|item| item == "Auto" || item == "Off"));

    // Old 3DS excludes N3DS-only snes9x2010 and snes9x.
    let o3ds = options_for(&snes, &[snes9x], &prefs, ConsoleModel::Old3ds).unwrap();
    let old_labels: Vec<String> = o3ds.targets.iter().map(|target| mode_label(target, System::Snes)).collect();
    assert!(!old_labels.iter().any(|item| item.contains("Snes9x 2010")));
    assert!(old_labels.iter().any(|item| item == "HOME icon (Snes9x 2005)"));
    assert!(old_labels.iter().any(|item| item == "Snes9x for 3DS"));

    // Compatible standalone save vs unsafe standalone save notes.
    let ra_snes = LaunchTarget::RomFolder { core: Some("snes9x2010".into()) };
    let sa_snes = LaunchTarget::Standalone(StandaloneEmu::Snes9x3ds);
    let compat_note = save_note(&snes, &ra_snes, &sa_snes, ConsoleModel::New3ds);
    assert!(compat_note.contains("compatible"), "{compat_note}");
    assert!(compat_note.contains("emulator menu"), "{compat_note}");

    let gb = EmulatedRow { rom_path: GB_ROM.into(), name: "Starlight".into(), system: System::Gb, wrapper: None };
    let ra_gb = LaunchTarget::RomFolder { core: Some("gambatte".into()) };
    let sa_gameyob = LaunchTarget::Standalone(StandaloneEmu::GameYob);
    let unsafe_gb = save_note(&gb, &ra_gb, &sa_gameyob, ConsoleModel::New3ds);
    assert!(unsafe_gb.contains("never migrated"), "{unsafe_gb}");

    let md = EmulatedRow { rom_path: MD_ROM.into(), name: "Comet".into(), system: System::Md, wrapper: None };
    let ra_md = LaunchTarget::RomFolder { core: Some("genesis_plus_gx".into()) };
    let sa_pico = LaunchTarget::Standalone(StandaloneEmu::PicoDrive3ds);
    let unsafe_md = save_note(&md, &ra_md, &sa_pico, ConsoleModel::New3ds);
    assert!(unsafe_md.contains("never migrated"), "{unsafe_md}");
}

#[test]
fn home_limit_warns_above_300_but_allows_core_switch_in_place() {
    let mut titles: Vec<Title> = (0..300u64).map(|i| title_with_id(0x0004_0000_0F01_0000 + (i << 8), "")).collect();
    let builds: Vec<Build> =
        titles.iter().map(|title| Build { id: title.id, media: Media::Sd, version: 0, size: title.size }).collect();
    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    for title in &titles {
        fake.host.add_title(title.clone());
    }
    let mut bench = Bench::on_console("la-limit-300", &answered(), fake);
    put(bench.app.sd.as_ref(), GB_ROM, b"GB-ROM");
    bench.fake.listing().list(&Shelf(builds), None).unwrap();
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(4));
    bench.screens();
    pick(&mut bench, "Starlight Harbor");
    bench.press(Key::A);

    // Open Launch as picker and select HOME icon (Gambatte).
    bench.tap(Touch::Row(1));
    let (top, bottom) = bench.screens();
    assert!(matches!(top.body, Top::Setting(_)), "top shows option help");
    let Bottom::Menu(menu) = bottom.body else { panic!("expected menu with picker") };
    let picker = menu.picker.expect("picker open");
    let home_idx = picker.options.iter().position(|opt| opt == "HOME icon (Gambatte)").unwrap();
    bench.tap(Touch::Row(home_idx));

    // Must stop on 300-title warning notice.
    let (_, bottom) = bench.screens();
    let Bottom::Notice(notice) = bottom.body else { panic!("expected 300-title notice") };
    assert_eq!(notice.title, language::string(Label::PromptHomeLimitTitle));
    assert!(notice.lines[0].text.contains("301"));
    assert_eq!(notice.lines[0].tone, Tone::Warn);

    // Keep in folder returns to Options without starting an install.
    bench.press(Key::B);
    assert!(matches!(bench.screens().1.body, Bottom::Menu(_)));
    let has_install = |bench: &Bench| {
        bench
            .app
            .state
            .finished()
            .into_iter()
            .any(|item| matches!(item, Finished::Job(done) if done.job.kind == Kind::Install))
    };
    assert!(!has_install(&bench));

    // Pressing Y ("Build anyway") starts the conversion job.
    bench.tap(Touch::Row(1));
    let (_, mid) = bench.screens();
    assert!(matches!(mid.body, Bottom::Menu(ref menu) if menu.picker.is_some()));
    bench.tap(Touch::Row(home_idx));
    assert!(matches!(bench.screens().1.body, Bottom::Notice(_)));
    bench.press(Key::Y);
    wait_until(
        || {
            bench.screens();
            bench.nav.titles.is_launch_as_idle()
        },
        "build anyway finished",
    );
    assert!(has_install(&bench), "Build anyway queued the job");

    // Switching core on an existing icon at 300 never warns.
    let existing_id = titles[0].id;
    titles[0].starts = wrapper_family(existing_id, GB_ROM, "gambatte", true).base.unwrap().starts;
    let wrapped = Listed::Title {
        family: Arc::new(wrapper_family(existing_id, GB_ROM, "gambatte", true)),
        news: News::default(),
    };
    let mut bench_switch = bench_on_row("la-limit-switch", wrapped, &titles, true);
    put(bench_switch.app.sd.as_ref(), GB_ROM, b"GB-ROM");
    bench_switch.tap(Touch::Row(1));
    let Bottom::Menu(menu) = bench_switch.screens().1.body else { panic!("expected picker") };
    let gearboy_idx = menu.picker.unwrap().options.iter().position(|opt| opt == "HOME icon (Gearboy)").unwrap();
    bench_switch.tap(Touch::Row(gearboy_idx));
    assert!(!matches!(bench_switch.screens().1.body, Bottom::Notice(_)), "in-place core switch never triggers 300 cap");
}

#[test]
fn home_icon_to_rom_folder_uninstalls_wrapper_keeps_files_and_saves_pref() {
    let family = wrapper_family(WRAPPER_ID, GB_ROM, "gambatte", true);
    let title = family.base.clone().unwrap();
    let row = Listed::Title { family: Arc::new(family), news: News::default() };
    let mut bench = bench_on_row("la-home-to-folder", row, &[title], true);
    put(bench.app.sd.as_ref(), GB_ROM, b"GB-ROM-DATA");
    put(bench.app.sd.as_ref(), GB_SAVE, b"RA-SAVE-DATA");

    bench.tap(Touch::Row(1));
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("expected picker") };
    let folder_idx = menu.picker.unwrap().options.iter().position(|opt| opt == "ROM folder (Gambatte)").unwrap();
    bench.tap(Touch::Row(folder_idx));
    wait_until(
        || {
            bench.screens();
            bench.nav.titles.is_launch_as_idle()
        },
        "conversion finished",
    );

    assert_eq!(*bench.fake.deleted.locked(), [WRAPPER_ID]);
    assert_eq!(bench.app.sd.read_all(GB_ROM).unwrap(), b"GB-ROM-DATA");
    assert_eq!(bench.app.sd.read_all(GB_SAVE).unwrap(), b"RA-SAVE-DATA");
    // Fake delete_title fails closed, keeping prefs unchanged.
    assert!(load_prefs(bench.app.sd.as_ref()).game(GB_ROM).is_none());
    let jobs: Vec<_> = bench
        .app
        .state
        .finished()
        .into_iter()
        .filter_map(|item| match item {
            Finished::Job(done) if done.job.kind != Kind::TitleScan => {
                Some((done.job.kind, done.job.subject, matches!(done.end, JobEnd::Failed(_))))
            }
            _ => None,
        })
        .collect();
    assert_eq!(jobs, [(Kind::Uninstall, Subject::Title("Starlight Harbor".into()), true)]);
}

#[test]
fn rom_folder_to_standalone_persists_pref_and_missing_kct_fails_cleanly() {
    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    let gameyob = title_with_id(StandaloneEmu::GameYob.title_ids()[0], "CTR-P-GYOB");
    fake.host.add_title(gameyob.clone());
    let mut bench = Bench::on_console("la-rom-standalone", &answered(), fake);
    bench.app = bench.app.with_core_source(crate::tests::cores::CORES_TEST_URL, None);
    put(bench.app.sd.as_ref(), GB_ROM, b"GB-ROM");
    let build = Build { id: gameyob.id, media: Media::Sd, version: 0, size: gameyob.size };
    bench.fake.listing().list(&Shelf(vec![build]), None).unwrap();
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(4));
    bench.screens();
    pick(&mut bench, "Starlight Harbor");
    bench.press(Key::A);

    // Pick GameYob standalone.
    bench.tap(Touch::Row(1));
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("expected picker") };
    let gy_idx = menu.picker.unwrap().options.iter().position(|opt| opt == "GameYob").unwrap();
    bench.tap(Touch::Row(gy_idx));
    wait_until(
        || {
            bench.screens();
            bench.nav.titles.is_launch_as_idle()
        },
        "pref save finished",
    );
    assert_eq!(load_prefs(bench.app.sd.as_ref()).game(GB_ROM), Some(&LaunchTarget::Standalone(StandaloneEmu::GameYob)));
    assert!(bench.app.sd.stat(EMU_PREFS_PATH).is_ok());

    // Pick HOME icon without cached `.kct` to test CoreMissing.
    bench.press(Key::A);
    assert_eq!(menu_rows(&bench)[1].name, language::string(Label::TitleLaunchAs));
    assert_eq!(menu_rows(&bench)[1].value, "GameYob");
    bench.tap(Touch::Row(1));
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("expected picker") };
    let home_idx = menu.picker.unwrap().options.iter().position(|opt| opt == "HOME icon (Gambatte)").unwrap();
    bench.tap(Touch::Row(home_idx));
    wait_until(
        || {
            bench.screens();
            bench.nav.titles.is_launch_as_idle()
        },
        "missing kct finished",
    );
    assert!(bench.fake.host.install_modes.locked().is_empty(), "AM never opened without template");
    let ended = bench.app.state.finished();
    assert!(ended.iter().any(|item| matches!(
        item,
        Finished::Job(done) if done.end == JobEnd::Failed(Failure::CoreMissing.into())
    )));
}
