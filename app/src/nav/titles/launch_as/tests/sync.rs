//! Live CoreSync and WebCoreFetcher tests for Launch as.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use server::emu::prefs::LaunchTarget;
use server::failure::Failure;
use server::homebrew::fetch::FetchError;
use server::host::{Served, Site};
use server::lock::LockExt;
use server::platform::{InstallMode, Titles};
use server::state::{Finished, Job, JobEnd, Kind, Reach, Subject, Which};
use server::titles::rows::{News, Row as Listed};
use server::toast::Toast;
use server::wrap::cia::unsigned_cert_chain;
use server::wrap::sync::jobs::load_prefs;
use server::wrap::sync::{CoreCacheFs, MANIFEST_FILE, MANIFEST_SIG_FILE};
use ui::model::{Bottom, Key, Tab, Touch};

use super::{GB_ROM, WRAPPER_ID, bench_on_row, put, wrapper_family};
use crate::app::App;
use crate::language;
use crate::nav::titles::Built;
use crate::nav::titles::launch::tests::{Shelf, pick};
use crate::platform::Platform;
use crate::tests::cores::{CORES_TEST_URL, build_kct, cores_pubkey, manifest_row, serve_core_files, signed_manifest};
use crate::tests::{Bench, Fake, answered, card, is_silent, package, trusted, wait_until};
use crate::whole::FsExt;

fn bench_on_gb_rom(fake: Fake, sd: Arc<dyn server::platform::Fs>, has_wifi: bool) -> Bench {
    let fake = Arc::new(fake);
    let app = App::trusting(fake.clone(), sd, trusted()).with_core_source(CORES_TEST_URL, Some(cores_pubkey()));
    app.update_settings(|current| *current = answered());
    let mut bench = Bench::with(app, fake);
    bench.view.status.has_wifi = has_wifi;
    bench.fake.listing().list(&Shelf(Vec::new()), None).unwrap();
    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens_at_rest();
    pick(&mut bench, "Starlight Harbor");
    bench.press(Key::A);
    bench
}

fn pick_option(bench: &mut Bench, label: &str) {
    bench.tap(Touch::Row(1));
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("expected picker menu") };
    let idx = menu.picker.expect("picker open").options.iter().position(|opt| opt == label).expect("option present");
    bench.tap(Touch::Row(idx));
}

fn wait_idle(bench: &mut Bench) {
    wait_until(
        || {
            bench.screens();
            bench.nav.titles.is_launch_as_idle()
        },
        "launch_as job finished",
    );
}

#[test]
fn live_sync_downloads_manifest_and_kct_builds_wrapper_and_switches_core() {
    let gb = build_kct("gambatte", 2, false, "gb,gbc");
    let gearboy = build_kct("gearboy", 3, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(
        1_800_000_100,
        &[
            manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc"),
            manifest_row("gearboy", &gearboy, "gearboy.kct", true, "gb,gbc"),
        ],
    );

    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    *fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());
    let sd = card("la-live-sync");
    put(sd.as_ref(), GB_ROM, b"GB-ROM-BYTES");
    let mut bench = bench_on_gb_rom(fake, sd, true);
    serve_core_files(
        &bench.fake,
        tsv,
        sig,
        &[("gambatte.kct", gb.bytes.clone()), ("gearboy.kct", gearboy.bytes.clone())],
    );

    pick_option(&mut bench, "HOME icon (Gambatte)");
    wait_idle(&mut bench);

    assert_eq!(*bench.fake.host.install_modes.locked(), [InstallMode::Replace]);
    let installed_titles = bench.fake.host.titles(false).unwrap();
    assert_eq!(installed_titles.len(), 1);
    let wrapper_id = installed_titles[0].id;
    assert_eq!(
        load_prefs(bench.app.sd.as_ref()).game(GB_ROM),
        Some(&LaunchTarget::HomeIcon { core: Some("gambatte".into()) })
    );
    assert!(bench.app.sd.stat(&CoreCacheFs::default_root().manifest_bundle_path()).is_ok());
    assert!(bench.app.sd.stat(&CoreCacheFs::default_root().kct_path("gambatte").unwrap()).is_ok());
    assert!(bench.toast().is_none());

    // Switching core fetches gearboy.kct and overwrites the same Title ID.
    let mut wrapped_title = installed_titles[0].clone();
    wrapped_title.starts = wrapper_family(wrapper_id, GB_ROM, "gambatte", true).base.unwrap().starts;
    let wrapped =
        Listed::Title { family: Arc::new(wrapper_family(wrapper_id, GB_ROM, "gambatte", true)), news: News::default() };
    bench.fake.host.add_title(wrapped_title);
    bench.screens_at_rest();
    let (stamp, turn) = (bench.app.plat.titles_stamp(), bench.app.plat.titles_turn());
    let homebrew = bench.nav.titles.homebrew.readings();
    bench.nav.titles.selected = wrapped.id();
    bench.nav.titles.shown = vec![wrapped];
    bench.nav.titles.title = crate::nav::RowCursor::default();
    bench.nav.titles.built =
        Some(Built { stamp, turn, view: server::config::View::default(), homebrew, search: 0, has_added: false });
    bench.nav.titles.open_menu();
    pick_option(&mut bench, "HOME icon (Gearboy)");
    wait_idle(&mut bench);

    assert_eq!(*bench.fake.host.install_modes.locked(), [InstallMode::Replace, InstallMode::Overwrite]);
    assert_eq!(
        load_prefs(bench.app.sd.as_ref()).game(GB_ROM),
        Some(&LaunchTarget::HomeIcon { core: Some("gearboy".into()) })
    );
    assert!(bench.app.sd.stat(&CoreCacheFs::default_root().kct_path("gearboy").unwrap()).is_ok());
}

#[test]
fn offline_fallback_uses_verified_cached_manifest_and_kct() {
    let gb = build_kct("gambatte", 2, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(1_800_000_200, &[manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc")]);

    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    fake.host.web_error = Some(FetchError::NoNetwork);
    *fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());
    let sd = card("la-live-offline");
    put(sd.as_ref(), GB_ROM, b"GB-ROM-OFFLINE");
    let cache = CoreCacheFs::default_root();
    cache.save_manifest(sd.as_ref(), &tsv, &sig).unwrap();
    put(sd.as_ref(), &cache.kct_path("gambatte").unwrap(), &gb.bytes);
    let mut bench = bench_on_gb_rom(fake, sd, false);

    pick_option(&mut bench, "HOME icon (Gambatte)");
    wait_idle(&mut bench);

    assert!(bench.fake.host.sites.asked().is_empty(), "verified cache skips network");
    assert_eq!(*bench.fake.host.install_modes.locked(), [InstallMode::Replace]);
    assert_eq!(
        load_prefs(bench.app.sd.as_ref()).game(GB_ROM),
        Some(&LaunchTarget::HomeIcon { core: Some("gambatte".into()) })
    );
}

#[test]
fn cancelling_during_manifest_refresh_honors_cancel_without_opening_am() {
    let gb = build_kct("gambatte", 2, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(1_800_000_300, &[manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc")]);

    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    *fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());
    let sd = card("la-live-cancel");
    put(sd.as_ref(), GB_ROM, b"GB-ROM");
    let mut bench = bench_on_gb_rom(fake, sd, true);
    let go = Arc::new(AtomicBool::new(false));
    bench
        .fake
        .host
        .sites
        .serve(&format!("{CORES_TEST_URL}/{MANIFEST_FILE}"), Site::Paused { bytes: tsv, at: 0, go: go.clone() });
    bench.fake.host.sites.serve(
        &format!("{CORES_TEST_URL}/{MANIFEST_SIG_FILE}"),
        Site::Body { length: Some(sig.len() as u64), bytes: sig },
    );
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);

    pick_option(&mut bench, "HOME icon (Gambatte)");
    wait_until(|| bench.app.state.transfer_count() > 0, "install job active");
    bench.app.state.cancel_from_console(Which::Every);
    go.store(true, Ordering::Release);
    wait_idle(&mut bench);

    assert!(bench.fake.host.install_modes.locked().is_empty());
    assert!(bench.toast().is_none(), "cancelled job never toasts an error");
    assert!(bench.app.state.finished().into_iter().any(|item| matches!(
        item,
        Finished::Job(done) if done.job.kind == Kind::Install && done.end == JobEnd::Cancelled
    )));
}

#[test]
fn bad_manifest_signature_fails_closed_without_opening_am() {
    let gb = build_kct("gambatte", 2, false, "gb,gbc");
    let (tsv, mut sig) =
        signed_manifest(1_800_000_400, &[manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc")]);
    sig[0] ^= 0xFF;

    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    *fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());
    let sd = card("la-live-badsig");
    put(sd.as_ref(), GB_ROM, b"GB-ROM");
    let mut bench = bench_on_gb_rom(fake, sd, true);
    serve_core_files(&bench.fake, tsv, sig, &[("gambatte.kct", gb.bytes)]);

    pick_option(&mut bench, "HOME icon (Gambatte)");
    wait_idle(&mut bench);

    assert!(bench.fake.host.install_modes.locked().is_empty());
    assert!(bench.app.state.finished().into_iter().any(|item| matches!(
        item,
        Finished::Job(done) if done.end == JobEnd::Failed(Failure::PublishedSignatureWrong.into())
    )));
    assert!(bench.toast().is_some());
}

#[test]
fn launch_as_holds_at_work_and_settling_and_aborts_on_closing() {
    let gb = build_kct("gambatte", 2, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(1_800_000_500, &[manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc")]);

    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    *fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());
    let sd = card("la-live-settling");
    put(sd.as_ref(), GB_ROM, b"GB-ROM");
    let mut bench = bench_on_gb_rom(fake, sd, true);
    bench.app.should_serve = false;
    serve_core_files(&bench.fake, tsv, sig, &[("gambatte.kct", gb.bytes)]);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);

    // Queued Launch as keeps is_at_work and is_settling true.
    let held = bench.fake.lane_pause.hold();
    pick_option(&mut bench, "HOME icon (Gambatte)");
    assert!(bench.app.is_at_work(), "Launch as counts as work");
    assert!(bench.app.is_settling(), "closing waits for Launch as");

    // Closing before worker runs aborts without opening AM.
    bench.app.state.begin_closing();
    drop(held);
    wait_idle(&mut bench);
    assert!(bench.fake.host.install_modes.locked().is_empty());
    assert!(bench.toast().is_none(), "closing never toasts an error");
    assert!(!bench.app.is_at_work() && !bench.app.is_settling());
}

#[test]
fn launch_as_harvests_failure_and_completion_across_home_and_system_tabs() {
    let gb = build_kct("gambatte", 2, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(1_800_000_600, &[manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc")]);

    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    *fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());
    let sd = card("la-cross-tab-harvest");
    put(sd.as_ref(), GB_ROM, b"GB-ROM");
    let mut bench = bench_on_gb_rom(fake, sd, true);
    serve_core_files(&bench.fake, tsv, sig, &[]);
    bench
        .fake
        .host
        .sites
        .serve(&format!("{CORES_TEST_URL}/gambatte.kct"), Site::File(Served { busy: 10, ..Served::default() }));
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);

    // Switch to Home while HTTP 503 fails Launch as.
    let held = bench.fake.lane_pause.hold();
    pick_option(&mut bench, "HOME icon (Gambatte)");
    bench.tap(Touch::Tab(Tab::Home));
    bench.screens();
    drop(held);
    wait_until(
        || {
            bench.screens();
            bench.nav.titles.is_launch_as_idle()
        },
        "Home tab harvested Launch as failure",
    );
    let toast = bench.toast().expect("HTTP 503 toast harvested on Home");
    assert!(toast.contains("503") && !toast.contains("()"), "{toast}");

    // Switch to System while successful Launch as completes via prepare.
    bench.fake.host.sites.serve(
        &format!("{CORES_TEST_URL}/gambatte.kct"),
        Site::Body { length: Some(gb.bytes.len() as u64), bytes: gb.bytes },
    );
    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens();
    bench.press(Key::A);
    let rechecks_before = bench.fake.wraps.rechecks.load(Ordering::Acquire);
    let held = bench.fake.lane_pause.hold();
    pick_option(&mut bench, "HOME icon (Gambatte)");
    bench.tap(Touch::Tab(Tab::System));
    bench.screens();
    drop(held);
    wait_until(
        || {
            bench.screens();
            bench.nav.titles.is_launch_as_idle()
        },
        "System tab harvested Launch as completion",
    );
    assert!(bench.fake.wraps.rechecks.load(Ordering::Acquire) > rechecks_before);
    assert!(bench.nav.titles.built.is_none(), "titles marked for reload");
    assert!(bench.toast().is_none());

    // Tick while on Home also harvests completion and bumps news.
    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens();
    bench.press(Key::A);
    let news_before = bench.nav.news;
    let held = bench.fake.lane_pause.hold();
    pick_option(&mut bench, "ROM folder (Gambatte)");
    bench.tap(Touch::Tab(Tab::Home));
    bench.screens();
    drop(held);
    wait_until(
        || {
            bench.nav.tick(&bench.app, true);
            bench.nav.titles.is_launch_as_idle()
        },
        "Home tab tick harvested Launch as completion",
    );
    assert!(bench.nav.news > news_before, "tick records Launch as outcome");
    assert!(bench.toast().is_none());
}

#[test]
fn launch_as_build_holds_installer_slot_until_finished() {
    const QUEUED_CIA_ID: u64 = 0x0004_0000_0077_7700;
    let gb = build_kct("gambatte", 2, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(1_800_000_700, &[manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc")]);

    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    *fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());
    let sd = card("la-holds-installer");
    put(sd.as_ref(), GB_ROM, b"GB-ROM");
    let mut bench = bench_on_gb_rom(fake, sd, true);
    let go = Arc::new(AtomicBool::new(false));
    serve_core_files(&bench.fake, tsv, sig, &[]);
    bench
        .fake
        .host
        .sites
        .serve(&format!("{CORES_TEST_URL}/gambatte.kct"), Site::Paused { bytes: gb.bytes, at: 0, go: go.clone() });

    let mut game = package();
    game[0x21CC..0x21D4].copy_from_slice(&QUEUED_CIA_ID.to_be_bytes());
    bench.app.sd.write_all("/game.cia", &game).unwrap();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);

    pick_option(&mut bench, "HOME icon (Gambatte)");
    wait_until(
        || bench.app.state.with_transfers(|list| list.iter().any(|it| it.job().kind == Kind::Install)),
        "Launch as build started",
    );
    let installer = bench.app.installer().unwrap();
    assert!(installer.hold().is_none(), "Launch as build holds install queue");

    installer.install_file("/game.cia", "game.cia", false).unwrap();
    let (_tx, quiet) = mpsc::channel::<()>();
    assert!(is_silent(&quiet));
    assert!(bench.app.state.finished_installs().is_empty());
    assert!(bench.fake.host.install_modes.locked().is_empty());
    assert!(bench.fake.host.installed.locked().is_empty());
    assert!(installer.has_card("/game.cia"));

    go.store(true, Ordering::Release);
    wait_idle(&mut bench);
    wait_until(|| bench.app.state.finished_installs().len() == 1, "queued CIA finished");

    let ended = bench.app.state.finished();
    let is_wrap = |done: &Finished| matches!(done, Finished::Job(job) if job.job.kind == Kind::Install && job.end == JobEnd::Done);
    let (wrap, install) =
        (ended.iter().position(is_wrap), ended.iter().position(|done| matches!(done, Finished::Install(_))));
    assert!(wrap.is_some() && wrap < install, "{ended:?}");
    assert_eq!(*bench.fake.host.install_modes.locked(), [InstallMode::Replace, InstallMode::Replace]);
    assert!(bench.fake.host.titles(false).unwrap().iter().any(|title| title.id == QUEUED_CIA_ID));
}

#[test]
fn held_installer_refuses_launch_as_build_and_remove_but_allows_save_pref() {
    let gb = build_kct("gambatte", 2, false, "gb,gbc");
    let (tsv, sig) = signed_manifest(1_800_000_800, &[manifest_row("gambatte", &gb, "gambatte.kct", true, "gb,gbc")]);

    let mut fake = Fake::new();
    fake.is_new_3ds = true;
    *fake.wraps.cert_chain.locked() = Some(unsigned_cert_chain());
    let sd = card("la-held-build-pref");
    put(sd.as_ref(), GB_ROM, b"GB-ROM");
    let mut bench = bench_on_gb_rom(fake, sd, true);
    serve_core_files(&bench.fake, tsv, sig, &[("gambatte.kct", gb.bytes)]);

    let installer = bench.app.installer().unwrap();
    let held = installer.hold().expect("installer slot free");
    let already = language::cause(&Failure::AlreadyRunning.into());

    // Build fails cleanly without calling begin_install.
    pick_option(&mut bench, "HOME icon (Gambatte)");
    wait_idle(&mut bench);
    assert!(bench.fake.host.install_modes.locked().is_empty(), "begin_install skipped while held");
    let raised = bench.app.refusals.take_toast().expect("Build AlreadyRunning toast");
    assert_eq!(raised.toast, Toast::NotStarted);
    assert!(raised.values[0].eq_ignore_ascii_case(&already), "{:?}", raised.values);

    // SavePref only writes emu.ini and still succeeds while held.
    bench.press(Key::A);
    pick_option(&mut bench, "ROM folder (Gearboy)");
    wait_idle(&mut bench);
    assert!(bench.toast().is_none());
    assert_eq!(
        load_prefs(bench.app.sd.as_ref()).game(GB_ROM),
        Some(&LaunchTarget::RomFolder { core: Some("gearboy".into()) })
    );
    drop(held);

    // Remove fails cleanly without calling delete_title while held.
    let family = wrapper_family(WRAPPER_ID, GB_ROM, "gambatte", true);
    let title = family.base.clone().unwrap();
    let row = Listed::Title { family: Arc::new(family), news: News::default() };
    let mut remove = bench_on_row("la-held-remove", row.clone(), std::slice::from_ref(&title), true);
    put(remove.app.sd.as_ref(), GB_ROM, b"GB-ROM");
    let rm_installer = remove.app.installer().unwrap();
    let held = rm_installer.hold().expect("remove installer slot free");
    pick_option(&mut remove, "ROM folder (Gambatte)");
    wait_idle(&mut remove);
    assert!(remove.fake.deleted.locked().is_empty(), "delete_title skipped while held");
    let raised = remove.app.refusals.take_toast().expect("Remove AlreadyRunning toast");
    assert_eq!(raised.toast, Toast::NotStarted);
    assert!(raised.values[0].eq_ignore_ascii_case(&already), "{:?}", raised.values);
    drop(held);

    // Active ticket sweep reports SweepRunning on Remove.
    let mut sweep_bench = bench_on_row("la-held-remove-sweep", row, &[title], true);
    put(sweep_bench.app.sd.as_ref(), GB_ROM, b"GB-ROM");
    let sw_installer = sweep_bench.app.installer().unwrap();
    let _sweep = sweep_bench.app.state.begin(Job::new(Kind::Delete, Subject::UnusedTickets), 1, Reach::Anywhere);
    let held = sw_installer.hold().expect("sweep installer slot free");
    pick_option(&mut sweep_bench, "ROM folder (Gambatte)");
    wait_idle(&mut sweep_bench);
    assert!(sweep_bench.fake.deleted.locked().is_empty(), "delete_title skipped during sweep");
    let sweep = language::cause(&Failure::SweepRunning.into());
    let raised = sweep_bench.app.refusals.take_toast().expect("Remove SweepRunning toast");
    assert_eq!(raised.toast, Toast::NotStarted);
    assert!(raised.values[0].eq_ignore_ascii_case(&sweep), "{:?}", raised.values);
    drop(held);
}
