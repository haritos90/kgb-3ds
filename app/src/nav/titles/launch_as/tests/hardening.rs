//! Regression tests for Launch as safety and launch routing.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Condvar, Mutex};

use server::emu::prefs::{LaunchTarget, Prefs, SystemOverride};
use server::emu::{ConsoleModel, StandaloneEmu};
use server::failure::Failure;
use server::lock::LockExt;
use server::platform::{Media, Power, Runner, Starts, Title};
use server::retroarch::{self, Core, System};
use server::roms::{Rom, RomKind};
use server::state::{Finished, Kind};
use server::titles::Family;
use server::titles::kept::Build;
use server::titles::rows::{News, Row as Listed};
use ui::Label;
use ui::model::{Bottom, Key, Tab, Touch};

use super::super::ConvertOutcome;
use super::super::options::{EmulatedRow, options_for};
use super::{GB_ROM, SNES_ROM, bench_on_row, menu_rows, put, title_with_id, wrapper_family};
use crate::language;
use crate::nav::tests::{confirm, prompt, words};
use crate::nav::titles::launch::tests::{Shelf, pick};
use crate::nav::titles::page::Page;
use crate::platform::Platform;
use crate::tests::{Bench, Fake, Installed, answered, wait_until};

const EXTRA_WRAPPER: u64 = 0x0004_0000_0F55_6600;

/// Releases the worker barrier even if an assertion panics.
struct GateRelease(Arc<(Mutex<bool>, Condvar)>);

impl Drop for GateRelease {
    fn drop(&mut self) {
        *self.0.0.locked() = true;
        self.0.1.notify_all();
    }
}

fn powered(bench: &Bench) -> Vec<Power> {
    bench.fake.host.power.locked().clone()
}

fn refused(bench: &mut Bench) -> (String, String) {
    let asked = prompt(bench);
    let (title, _, lines) = words(&asked);
    assert_eq!(title, "Cannot launch");
    assert!(asked.confirm.is_none());
    bench.press(Key::B);
    assert!(powered(bench).is_empty());
    (lines[0].clone(), lines[1].clone())
}

#[test]
fn known_sd_detects_standalones_and_unread_titles_fail_closed() {
    let snes9x_id = StandaloneEmu::Snes9x3ds.title_ids()[0];
    let mut installed: Vec<Installed> = (0..300u64)
        .map(|i| Installed { id: 0x0004_0000_0F01_0000 + (i << 8), media: Media::Sd, version: 0, product: "" })
        .collect();
    installed[0] = Installed { id: snes9x_id, media: Media::Sd, version: 0, product: "CTR-P-SNSX" };

    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    let mut bench = Bench::on_console("la-known-sd", &answered(), fake);
    put(bench.app.sd.as_ref(), SNES_ROM, b"SNES");
    // Only SD titles listed; NAND listing fails.
    bench.relist_without_nand(&installed);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(4));
    bench.screens();
    pick(&mut bench, "Lantern Quest");
    bench.press(Key::A);

    // Detects Snes9x for 3DS and enforces 300-title warning.
    bench.tap(Touch::Row(1));
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("expected picker") };
    let picker = menu.picker.expect("picker open under Known::Sd");
    assert!(picker.options.iter().any(|opt| opt == "Snes9x for 3DS"), "{:?}", picker.options);
    let home_idx = picker.options.iter().position(|opt| opt == "HOME icon (Snes9x 2010)").unwrap();
    bench.tap(Touch::Row(home_idx));
    assert!(matches!(bench.screens().1.body, Bottom::Notice(_)), "300-title warning fires under Known::Sd");
    bench.press(Key::B);

    // Forgetting titles disables Launch as and refuses cleanly.
    bench.fake.listing().forget();
    assert!(!bench.nav.titles.has_launch_as(&bench.app));
    let emulated =
        EmulatedRow { rom_path: SNES_ROM.into(), name: "Lantern Quest".into(), system: System::Snes, wrapper: None };
    let frame = crate::nav::Frame::new(&bench.app, &bench.view);
    bench.nav.titles.apply_launch_as(
        &frame,
        emulated,
        LaunchTarget::HomeIcon { core: Some("snes9x2010".into()) },
        None,
    );
    assert!(bench.nav.titles.is_launch_as_idle(), "no job started when titles unread");
    let raised = bench.app.refusals.take_toast().expect("TitlesUnread refusal toast");
    assert_eq!(raised.values.len(), 1);
    assert!(
        raised.values[0].eq_ignore_ascii_case(&language::cause(&Failure::TitlesUnread.into())),
        "{:?}",
        raised.values
    );
}

#[test]
fn in_place_core_swap_above_300_never_warns_but_new_icon_warns() {
    let mut titles: Vec<Title> = (0..301u64).map(|i| title_with_id(0x0004_0000_0F02_0000 + (i << 8), "")).collect();
    let existing_id = titles[0].id;
    let family = wrapper_family(existing_id, GB_ROM, "gambatte", true);
    titles[0].starts = family.base.as_ref().unwrap().starts.clone();

    let wrapped = Listed::Title { family: Arc::new(family), news: News::default() };
    let mut bench_swap = bench_on_row("la-over300-swap", wrapped, &titles, true);
    put(bench_swap.app.sd.as_ref(), GB_ROM, b"GB");
    bench_swap.tap(Touch::Row(1));
    let Bottom::Menu(menu) = bench_swap.screens().1.body else { panic!("expected picker") };
    let gearboy_idx = menu.picker.unwrap().options.iter().position(|opt| opt == "HOME icon (Gearboy)").unwrap();
    bench_swap.tap(Touch::Row(gearboy_idx));
    assert!(!matches!(bench_swap.screens().1.body, Bottom::Notice(_)), "in-place swap at 301 must not warn");

    // New icon at 301 SD titles must warn.
    let rom_row = Listed::Rom {
        rom: Arc::new(Rom { kind: RomKind::Retro(System::Snes), path: SNES_ROM.into(), ..Rom::default() }),
    };
    let mut bench_new = bench_on_row("la-over300-new", rom_row, &titles, true);
    put(bench_new.app.sd.as_ref(), SNES_ROM, b"SNES");
    bench_new.tap(Touch::Row(1));
    let Bottom::Menu(menu) = bench_new.screens().1.body else { panic!("expected picker") };
    let home_idx = menu.picker.unwrap().options.iter().position(|opt| opt == "HOME icon (Snes9x 2010)").unwrap();
    bench_new.tap(Touch::Row(home_idx));
    let Bottom::Notice(notice) = bench_new.screens().1.body else { panic!("expected 300-title warning") };
    assert!(notice.lines[0].text.contains("302"), "{}", notice.lines[0].text);
}

#[test]
fn unoffered_core_and_third_party_forwarder_convert_to_option_zero() {
    // Unoffered snes9x2010 wrapper on Old 3DS never aliases zero.
    let n3ds_family = wrapper_family(EXTRA_WRAPPER, SNES_ROM, "snes9x2010", true);
    let n3ds_title = n3ds_family.base.clone().unwrap();
    let n3ds_row = Listed::Title { family: Arc::new(n3ds_family), news: News::default() };
    let mut on_o3ds = bench_on_row("la-unoffered-o3ds", n3ds_row, &[n3ds_title], false);
    put(on_o3ds.app.sd.as_ref(), SNES_ROM, b"SNES");
    assert_eq!(menu_rows(&on_o3ds)[1].value, "HOME icon (Snes9x 2010)");

    on_o3ds.tap(Touch::Row(1));
    let Bottom::Menu(menu) = on_o3ds.screens().1.body else { panic!("expected picker") };
    let picker = menu.picker.expect("picker open");
    assert_eq!(picker.selected, None, "incompatible wrapper must not mark index 0 selected");
    assert_eq!(picker.options[0], "HOME icon (Snes9x 2005)");
    on_o3ds.tap(Touch::Row(0));
    wait_until(
        || {
            on_o3ds.screens();
            on_o3ds.nav.titles.is_launch_as_idle()
        },
        "o3ds conversion finished",
    );
    assert!(
        on_o3ds
            .app
            .state
            .finished()
            .into_iter()
            .any(|item| matches!(item, Finished::Job(done) if done.job.kind == Kind::Install)),
        "selecting option 0 must convert instead of no-op"
    );

    // Third-party forwarder never aliases option zero.
    let card_starts = Starts { path: GB_ROM.into(), is_there: Some(true), runner: Runner::Card, ..Starts::default() };
    let card_title = Title {
        id: EXTRA_WRAPPER,
        media: Some(Media::Sd),
        size: 4096,
        starts: Some(Arc::new(card_starts)),
        ..Title::default()
    };
    let card_family = Family {
        id: EXTRA_WRAPPER,
        name: "Starlight Harbor".into(),
        base: Some(card_title.clone()),
        ..Family::default()
    };
    let card_row = Listed::Title { family: Arc::new(card_family), news: News::default() };
    let mut on_card = bench_on_row("la-third-party-fwd", card_row, &[card_title], true);
    put(on_card.app.sd.as_ref(), GB_ROM, b"GB");
    assert_eq!(menu_rows(&on_card)[1].value, language::string(Label::FlagHomeMenu));
    on_card.tap(Touch::Row(1));
    let Bottom::Menu(menu) = on_card.screens().1.body else { panic!("expected picker") };
    let picker = menu.picker.expect("picker open");
    assert_eq!(picker.selected, None, "third-party forwarder has no matching option");
    on_card.tap(Touch::Row(0));
    wait_until(
        || {
            on_card.screens();
            on_card.nav.titles.is_launch_as_idle()
        },
        "third-party conversion finished",
    );
    assert!(
        on_card
            .app
            .state
            .finished()
            .into_iter()
            .any(|item| matches!(item, Finished::Job(done) if done.job.kind == Kind::Install)),
        "selecting option 0 must convert third-party forwarder"
    );
}

#[test]
fn unverified_wrapper_and_protected_titles_are_hidden_and_system_prefs_drive_defaults() {
    // Unverified wrapper stays hidden.
    let mut unverified = wrapper_family(EXTRA_WRAPPER, GB_ROM, "gambatte", true);
    Arc::make_mut(unverified.base.as_mut().unwrap().starts.as_mut().unwrap()).is_there = None;
    let on_unverified =
        bench_on_row("la-unverified", Listed::Title { family: Arc::new(unverified), news: News::default() }, &[], true);
    assert!(!menu_rows(&on_unverified).iter().any(|row| row.name == language::string(Label::TitleLaunchAs)));

    // RetroArch core title stays hidden even with starts.
    let gambatte_id = Core::by_key("gambatte").unwrap().title_id();
    let ra_core = wrapper_family(gambatte_id, GB_ROM, "gambatte", true);
    let on_ra =
        bench_on_row("la-ra-protected", Listed::Title { family: Arc::new(ra_core), news: News::default() }, &[], true);
    assert!(!menu_rows(&on_ra).iter().any(|row| row.name == language::string(Label::TitleLaunchAs)));

    // `[systems]` override drives active mode and default badge.
    let mut prefs = Prefs::default();
    assert!(prefs.set_system("gb", SystemOverride::Concrete(LaunchTarget::RomFolder { core: Some("gearboy".into()) })));
    let gb = EmulatedRow { rom_path: GB_ROM.into(), name: "Starlight".into(), system: System::Gb, wrapper: None };
    let offer = options_for(&gb, &[], &prefs, ConsoleModel::New3ds).unwrap();
    let expected = LaunchTarget::RomFolder { core: Some("gearboy".into()) };
    let idx = offer.targets.iter().position(|target| target == &expected).unwrap();
    assert_eq!(offer.active, expected);
    assert_eq!(offer.current, Some(idx));
    assert_eq!(offer.default, Some(idx));
}

#[test]
fn busy_launch_as_disables_menu_actions_and_row_switch_clears_sheets() {
    let gb_row =
        Listed::Rom { rom: Arc::new(Rom { kind: RomKind::Retro(System::Gb), path: GB_ROM.into(), ..Rom::default() }) };
    let mut bench = bench_on_row("la-busy-sheets", gb_row.clone(), &[], true);

    // Hold Launch as lane busy on a background barrier.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let release = GateRelease(Arc::clone(&gate));
    let gate_worker = Arc::clone(&gate);
    assert!(bench.nav.titles.launch_as.lane.start(&bench.app, move || {
        let mut ready = gate_worker.0.locked();
        while !*ready {
            ready = gate_worker.1.wait(ready).unwrap();
        }
        ConvertOutcome { result: Ok(()), relist_titles: false }
    }));

    let rows = menu_rows(&bench);
    assert!(!rows[0].is_enabled, "Launch disabled while Launch as runs");
    assert!(!rows[1].is_enabled, "Launch as disabled while busy");
    assert!(!rows.last().unwrap().is_enabled, "Uninstall disabled while Launch as runs");

    // Direct spawn while busy refuses with AlreadyRunning.
    bench.nav.titles.spawn_save_pref(
        &bench.app,
        GB_ROM.into(),
        LaunchTarget::RomFolder { core: Some("gambatte".into()) },
    );
    let raised = bench.app.refusals.take_toast().expect("AlreadyRunning toast");
    assert_eq!(raised.values.len(), 1);
    assert!(
        raised.values[0].eq_ignore_ascii_case(&language::cause(&Failure::AlreadyRunning.into())),
        "{:?}",
        raised.values
    );

    // Release barrier and drain worker.
    drop(release);
    wait_until(
        || {
            bench.screens();
            bench.nav.titles.is_launch_as_idle()
        },
        "barrier job drained",
    );
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);

    // Moving cursor to another row clears open sheets.
    let second = Listed::Rom {
        rom: Arc::new(Rom { kind: RomKind::Retro(System::Snes), path: SNES_ROM.into(), ..Rom::default() }),
    };
    bench.nav.titles.shown = vec![gb_row, second];
    bench.nav.titles.select(0);
    bench.nav.titles.open_menu();
    bench.nav.titles.open_launch_as(&bench.app);
    assert!(bench.nav.titles.page == Page::LaunchAs);
    assert!(bench.nav.titles.launch_as.pick.is_some());
    bench.nav.titles.select(1);
    assert!(bench.nav.titles.launch_as.pick.is_none(), "row change clears picker sheet");
    assert!(bench.nav.titles.launch_as.limit.is_none(), "row change clears limit sheet");
    assert!(bench.nav.titles.page == Page::Panel);
}

#[test]
fn launch_honors_emu_ini_standalone_per_game_and_system_core_overrides() {
    // Per-game standalone override launches Snes9x without RetroArch cores.
    let snes9x_id = StandaloneEmu::Snes9x3ds.title_ids()[0];
    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    fake.host.add_title(title_with_id(snes9x_id, "CTR-P-SNSX"));
    let mut bench = Bench::on_console("la-launch-sa", &answered(), fake);
    put(bench.app.sd.as_ref(), SNES_ROM, b"SNES");
    let mut prefs = Prefs::default();
    assert!(prefs.set_game(SNES_ROM, LaunchTarget::Standalone(StandaloneEmu::Snes9x3ds)));
    bench.app.emu_prefs.apply(&bench.app, prefs.clone());
    let builds = vec![Build { id: snes9x_id, media: Media::Sd, version: 0, size: 4096 }];
    bench.fake.listing().list(&Shelf(builds), None).unwrap();
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(4));
    bench.screens();
    pick(&mut bench, "Lantern Quest");
    bench.press(Key::A);
    bench.tap(Touch::Row(0));
    let (title, name, _) = words(&prompt(&mut bench));
    assert_eq!((title.as_str(), name.as_str()), ("Launch?", "Lantern Quest"));
    confirm(&mut bench);
    assert_eq!(powered(&bench), [Power::Launch(snes9x_id, Media::Sd)]);

    // Missing explicit standalone refuses instead of falling back.
    let mut missing = Bench::on_console("la-launch-sa-miss", &answered(), Fake::new());
    put(missing.app.sd.as_ref(), SNES_ROM, b"SNES");
    missing.app.emu_prefs.apply(&missing.app, prefs);
    missing.fake.listing().list(&Shelf(Vec::new()), None).unwrap();
    missing.tap(Touch::Tab(Tab::Titles));
    missing.tap(Touch::Filter(4));
    missing.screens();
    pick(&mut missing, "Lantern Quest");
    missing.press(Key::A);
    missing.tap(Touch::Row(0));
    assert!(refused(&mut missing).0.contains("Snes9x for 3DS"));

    // Per-game core override launches Gearboy over Gambatte.
    let gambatte = Core::by_key("gambatte").unwrap();
    let gambatte_id = gambatte.title_id();
    let gearboy = Core::by_key("gearboy").unwrap();
    let gearboy_id = gearboy.title_id();
    let mut fake_gb = Fake::new();
    fake_gb.is_new_3ds = true;
    fake_gb.host.add_title(title_with_id(gambatte_id, gambatte.product));
    fake_gb.host.add_title(title_with_id(gearboy_id, gearboy.product));
    let mut bench_gb = Bench::on_console("la-launch-gearboy", &answered(), fake_gb);
    put(bench_gb.app.sd.as_ref(), GB_ROM, b"GB");
    let mut gb_prefs = Prefs::default();
    assert!(gb_prefs.set_game(GB_ROM, LaunchTarget::RomFolder { core: Some("gearboy".into()) }));
    bench_gb.app.emu_prefs.apply(&bench_gb.app, gb_prefs);
    let gb_builds = vec![
        Build { id: gambatte_id, media: Media::Sd, version: 0, size: 4096 },
        Build { id: gearboy_id, media: Media::Sd, version: 0, size: 4096 },
    ];
    bench_gb.fake.listing().list(&Shelf(gb_builds.clone()), None).unwrap();
    bench_gb.tap(Touch::Tab(Tab::Titles));
    bench_gb.tap(Touch::Filter(4));
    bench_gb.screens();
    pick(&mut bench_gb, "Starlight Harbor");
    bench_gb.press(Key::A);
    bench_gb.tap(Touch::Row(0));
    assert_eq!(words(&prompt(&mut bench_gb)).2, [format!("Closes KGB; RetroArch starts it with {}", gearboy.name)]);
    confirm(&mut bench_gb);
    let expected_handoff = Arc::new(retroarch::handoff(GB_ROM).unwrap());
    assert_eq!(powered(&bench_gb), [Power::LaunchWith(gearboy_id, Media::Sd, expected_handoff.clone())]);

    // Per-system override launches Gearboy without per-game override.
    let mut fake_sys = Fake::new();
    fake_sys.is_new_3ds = true;
    fake_sys.host.add_title(title_with_id(gambatte_id, gambatte.product));
    fake_sys.host.add_title(title_with_id(gearboy_id, gearboy.product));
    let mut bench_sys = Bench::on_console("la-launch-sys-gearboy", &answered(), fake_sys);
    put(bench_sys.app.sd.as_ref(), GB_ROM, b"GB");
    let mut sys_prefs = Prefs::default();
    assert!(
        sys_prefs.set_system("gb", SystemOverride::Concrete(LaunchTarget::RomFolder { core: Some("gearboy".into()) }))
    );
    bench_sys.app.emu_prefs.apply(&bench_sys.app, sys_prefs);
    bench_sys.fake.listing().list(&Shelf(gb_builds), None).unwrap();
    bench_sys.tap(Touch::Tab(Tab::Titles));
    bench_sys.tap(Touch::Filter(4));
    bench_sys.screens();
    pick(&mut bench_sys, "Starlight Harbor");
    bench_sys.press(Key::A);
    bench_sys.tap(Touch::Row(0));
    confirm(&mut bench_sys);
    assert_eq!(powered(&bench_sys), [Power::LaunchWith(gearboy_id, Media::Sd, expected_handoff)]);
}

#[test]
fn explicit_override_checks_core_identity_and_names_missing_chosen_target() {
    let gambatte = Core::by_key("gambatte").unwrap();
    let gearboy = Core::by_key("gearboy").unwrap();
    let snes9x2010 = Core::by_key("snes9x2010").unwrap();

    // Wrong product code or GameCard must not match core.
    for (name, bad) in [
        ("la-bad-prod", Installed { id: gearboy.title_id(), media: Media::Sd, version: 0, product: "CTR-P-FAKE" }),
        (
            "la-card-core",
            Installed { id: gearboy.title_id(), media: Media::GameCard, version: 0, product: gearboy.product },
        ),
    ] {
        let mut fake = Fake::new();
        fake.is_new_3ds = true;
        let mut bench = Bench::on_console(name, &answered(), fake);
        put(bench.app.sd.as_ref(), GB_ROM, b"GB");
        let mut prefs = Prefs::default();
        assert!(prefs.set_game(GB_ROM, LaunchTarget::RomFolder { core: Some("gearboy".into()) }));
        bench.app.emu_prefs.apply(&bench.app, prefs);
        let installed =
            [Installed { id: gambatte.title_id(), media: Media::Sd, version: 0, product: gambatte.product }, bad];
        bench.read_titles(&installed);
        bench.tap(Touch::Tab(Tab::Titles));
        bench.tap(Touch::Filter(4));
        bench.screens();
        pick(&mut bench, "Starlight Harbor");
        bench.press(Key::A);
        bench.tap(Touch::Row(0));
        let (cause, fix) = refused(&mut bench);
        assert_eq!(cause, "Gearboy is not installed.", "{name}");
        assert!(fix.contains("Gearboy") && !fix.contains("Gambatte"), "{name}: {fix}");
    }

    // Missing standalone names itself even with RetroArch installed.
    let mut fake_sa = Fake::new();
    fake_sa.is_new_3ds = true;
    fake_sa.host.add_title(title_with_id(snes9x2010.title_id(), snes9x2010.product));
    let mut bench_sa = Bench::on_console("la-miss-sa-with-ra", &answered(), fake_sa);
    put(bench_sa.app.sd.as_ref(), SNES_ROM, b"SNES");
    let mut sa_prefs = Prefs::default();
    assert!(sa_prefs.set_game(SNES_ROM, LaunchTarget::Standalone(StandaloneEmu::Snes9x3ds)));
    bench_sa.app.emu_prefs.apply(&bench_sa.app, sa_prefs);
    let sa_builds = vec![Build { id: snes9x2010.title_id(), media: Media::Sd, version: 0, size: 4096 }];
    bench_sa.fake.listing().list(&Shelf(sa_builds), None).unwrap();
    bench_sa.tap(Touch::Tab(Tab::Titles));
    bench_sa.tap(Touch::Filter(4));
    bench_sa.screens();
    pick(&mut bench_sa, "Lantern Quest");
    bench_sa.press(Key::A);
    bench_sa.tap(Touch::Row(0));
    let (cause, fix) = refused(&mut bench_sa);
    assert_eq!(cause, "Snes9x for 3DS is not installed.");
    assert!(fix.contains("Snes9x for 3DS") && !fix.contains("Snes9x 2010"), "{fix}");

    // Installed core skipping `.sgb` still reports missing ending.
    let mut fake_sgb = Fake::new();
    fake_sgb.is_new_3ds = true;
    fake_sgb.host.add_title(title_with_id(gambatte.title_id(), gambatte.product));
    let mut bench_sgb = Bench::on_console("la-sgb-ending", &answered(), fake_sgb);
    let sgb = "/roms/gb/Pocket Hero.sgb";
    put(bench_sgb.app.sd.as_ref(), sgb, b"GB");
    let mut sgb_prefs = Prefs::default();
    assert!(sgb_prefs.set_game(sgb, LaunchTarget::RomFolder { core: Some("gambatte".into()) }));
    bench_sgb.app.emu_prefs.apply(&bench_sgb.app, sgb_prefs);
    let sgb_builds = vec![Build { id: gambatte.title_id(), media: Media::Sd, version: 0, size: 4096 }];
    bench_sgb.fake.listing().list(&Shelf(sgb_builds), None).unwrap();
    bench_sgb.tap(Touch::Tab(Tab::Titles));
    bench_sgb.tap(Touch::Filter(4));
    bench_sgb.screens();
    pick(&mut bench_sgb, "Pocket Hero");
    bench_sgb.press(Key::A);
    bench_sgb.tap(Touch::Row(0));
    let (cause, fix) = refused(&mut bench_sgb);
    assert_eq!(cause, "No installed Game Boy core opens .sgb files");
    assert!(fix.contains("Gearboy"), "{fix}");
}
