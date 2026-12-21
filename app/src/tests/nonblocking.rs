//! Runtime enforcement that the main UI thread never blocks.

use std::io;
use std::net::Ipv4Addr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

use server::card::dirs;
use server::config::registry::LIST;
use server::host::HostFs;
use server::install::Installer;
use server::install::link::LAST_LINKS_FILE;
use server::lock::LockExt;
use server::platform::{Console, Fs, HMAC_BYTES, Handoff, Media, Power, Space};
use server::signature::Key as SigningKey;
use server::state::{FinishedJob, Job, JobEnd, Kind, Reach, Subject, Unfinished};
use server::time::Formats;
use server::titles::started::{self, Jump};
use server::undo::{self, Deleting, Item};
use ui::model::{Key, Tab, Top, Touch};

use super::bench::root;
use super::{Bench, Fake, GuardedFs, MainThreadGuard, answered, card, own_floor};
use crate::lights::{Input, Lights, Shell};
use crate::meter::Meter;
use crate::platform::{Battery, Platform};
use crate::trial::Proof;
use crate::whole::FsExt;

const SAMPLE_LINK: &str = "https://files.example.com/packages/sample.cia";

/// Minimal `Shell` forwarding `drop_power` off the screen thread.
struct TestShell<'a> {
    bench: &'a Bench,
    now: Instant,
    is_home_allowed: bool,
}

impl Shell for TestShell<'_> {
    fn backlight(&mut self, _is_on: bool) -> io::Result<()> {
        Ok(())
    }

    fn is_lid_open(&mut self, _now: Instant) -> bool {
        true
    }

    fn refresh_lid(&mut self) {}

    fn refresh_lid_now(&mut self, _now: Instant) -> bool {
        true
    }

    fn is_home_allowed(&self) -> bool {
        self.is_home_allowed
    }

    fn set_home_allowed(&mut self, is_on: bool) {
        self.is_home_allowed = is_on;
    }

    fn set_sleep_allowed(&mut self, _is_on: bool) {}

    fn relit(&mut self) {}

    fn dim(&mut self, _share: u32) {}

    fn now(&self) -> Instant {
        self.now
    }

    fn drop_power(&mut self, action: &Power) {
        self.bench.app.noted_jumps.take_back_off_thread(&self.bench.app, action);
    }
}

/// Polls until `done` turns true, or panics on timeout.
fn wait_until(mut done: impl FnMut() -> bool, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Switches `bench` straight to `tab` without visiting others.
fn open_tab(bench: &mut Bench, tab: Tab) {
    bench.tap(Touch::Tab(tab));
    assert_eq!(bench.screens().1.tab, tab);
}

/// Starts a guarded bench with all workers on threads.
fn guarded_bench(name: &str, seed: impl FnOnce(&dyn Fs, &mut Fake)) -> Bench {
    let raw_sd = card(name);
    raw_sd.mkdirs(dirs::APP).unwrap();
    let settings = answered();
    settings.save(raw_sd.as_ref(), Formats::default()).unwrap();
    let mut fake = Fake::new();
    fake.all_workers_apart.store(true, Ordering::Relaxed);
    *fake.cached_ip.locked() = Some(Ipv4Addr::new(192, 168, 1, 10));
    seed(raw_sd.as_ref(), &mut fake);
    let sd = GuardedFs::wrapping(raw_sd, fake.guard.clone());
    Bench::on_fake(sd, fake)
}

/// Seeds one real undo entry on `sd` before arming.
fn seed_undo_entry(bench: &Bench) -> u32 {
    let bytes = b"hello undo world";
    bench.app.sd.write_all("/sample.txt", bytes).unwrap();
    let item = Item::stored(undo::Kind::Deleted, "/sample.txt", false, bytes.len() as u64);
    let mut deleting = Deleting::plan(bench.app.sd.as_ref(), &bench.app.state, vec![item]);
    deleting.delete(0, "/sample.txt").unwrap();
    let job = Job::new(Kind::Delete, Subject::Name("sample.txt".into()));
    let active = bench.app.state.begin(job, 1, Reach::Console);
    deleting.close(&active.transfer);
    let id = active.transfer.undo().expect("undo entry created");
    bench.app.state.finish_job(FinishedJob::new(&active.transfer, JobEnd::Done));
    drop(active);
    id
}

/// How many Down presses reach `undo_space` in Settings.
fn undo_space_steps() -> usize {
    LIST.iter().filter_map(|row| row.setting()).position(|row| row.entry.key == "undo_space").expect("undo_space row")
}

/// Whether the bottom screen shows a confirmation prompt.
fn has_prompt(bench: &mut Bench) -> bool {
    bench.screens().1.prompt.is_some()
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn guard_catches_main_thread_fs_and_platform_calls_but_allows_workers() {
    let dir = root("guard-sanity");
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let guard = MainThreadGuard::new();
    let fs = Arc::new(GuardedFs::new(HostFs::new(&dir).unwrap(), guard.clone()));
    let fake = Fake::new();
    let plat_guard = fake.guard.clone();

    assert!(fs.stat("/").is_ok());
    assert!(fake.battery().level.is_some());

    guard.arm();
    plat_guard.arm();

    assert!(catch_unwind(AssertUnwindSafe(|| fs.stat("/"))).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| fs.space())).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| fake.battery())).is_err());
    assert!(catch_unwind(AssertUnwindSafe(|| fake.info())).is_err());

    // Cached non-blocking reads stay legal on the main thread.
    let _ = fake.readings();
    let _ = fake.cached_ip();
    let _ = fake.ip();

    let fs_worker = fs.clone();
    thread::spawn(move || {
        assert!(fs_worker.stat("/").is_ok());
        assert!(fs_worker.space().is_ok());
    })
    .join()
    .unwrap();

    guard.disarm();
    plat_guard.disarm();
}

/// Exercises Home, Activity, Titles, Files, Music and System tabs.
fn tour_tabs(bench: &mut Bench, undo_id: u32) {
    open_tab(bench, Tab::Home);
    bench.screens();
    bench.press(Key::Y);
    bench.screens();
    bench.press(Key::B);
    bench.nav.typed(&bench.app, Some(SAMPLE_LINK.into()));
    bench.screens();

    bench.app.state.list_unfinished(Unfinished {
        id: "part-1".into(),
        link: SAMPLE_LINK.into(),
        name: "sample.cia".into(),
        held: 0,
        total: 100,
        size: 16,
        full: Some(SAMPLE_LINK.into()),
    });
    open_tab(bench, Tab::Activity);
    bench.screens();
    bench.app.delete_download("part-1".into());
    bench.app.cancel_all();
    assert!(undo_id > 0);

    bench.list_titles([0x0004_0000_0000_0100], Media::Sd);
    open_tab(bench, Tab::Titles);
    wait_until(
        || matches!(bench.screens().0.body, Top::Titles(panel) if panel.rows.rows.len() >= 2),
        "homebrew scan lane",
    );
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::B);

    for tab in [Tab::Files, Tab::Music, Tab::System] {
        open_tab(bench, tab);
        bench.screens();
    }
    // Exercise Music views, favorites, and playlist edits under guard.
    open_tab(bench, Tab::Music);
    wait_until(
        || {
            bench.nav.tick(&bench.app, true);
            matches!(bench.screens().0.body, Top::Files(_))
        },
        "music folder ready",
    );
    bench.press(Key::X);
    bench.press(Key::A);
    bench.tap(Touch::Filter(1));
    wait_until(
        || {
            bench.nav.tick(&bench.app, true);
            matches!(bench.screens().0.body, Top::Files(_))
        },
        "library index ready",
    );
    bench.tap(Touch::Filter(2));
    bench.screens();
    bench.tap(Touch::Filter(3));
    bench.screens();
    bench.press(Key::A);
    bench.nav.tick(&bench.app, true);
    bench.screens();
    bench.press(Key::B);
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.nav.typed(&bench.app, Some("Chill".into()));
    bench.nav.tick(&bench.app, true);
    bench.screens();
    open_tab(bench, Tab::System);
    bench.screens();
}

#[test]
fn ui_tour_runs_without_blocking_main_thread() {
    let raw_nand = card("nonblocking-tour-nand");
    let mut bench = guarded_bench("nonblocking-tour", |sd, fake| {
        sd.mkdirs("/3ds/tool").unwrap();
        sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
        sd.mkdirs("/music").unwrap();
        sd.write_all("/music/sample.wav", &crate::tests::wav()).unwrap();
        sd.write_all("/3ds/tool/tool.3dsx", b"3DSX").unwrap();
        sd.write_all("/3ds/tool/tool.smdh", b"SMDH").unwrap();
        sd.write_all("/sample.cia", b"not-a-cia").unwrap();
        sd.write_all(LAST_LINKS_FILE, format!("{SAMPLE_LINK}\n").as_bytes()).unwrap();
        *fake.nand_space.locked() = Some(Space { free: 1024, total: 2048 });
        *fake.nand_fs.locked() = Some(GuardedFs::wrapping(raw_nand, fake.guard.clone()));
        fake.plays.locked().replace(Vec::new());
    });
    bench.app.should_serve = false;
    let undo_id = seed_undo_entry(&bench);
    let jump = Jump { core: 0x0004_0000_0000_1234, at: 10, launches: None, path: "/roms/sample.gb".into() };
    started::note(bench.app.sd.as_ref(), jump.clone());
    let handoff = Arc::new(Handoff { parameter: Vec::new(), hmac: [0u8; HMAC_BYTES] });
    bench.app.noted_jumps.keep(handoff.clone(), jump);
    let mut proof = Proof::begin(&bench.app);
    let mut lights = Lights::starting(Instant::now());
    let mut meter = Meter::default();

    // Startup finished; arm guards for the full UI tour.
    bench.fake.guard.arm();

    // Core tick, status space/battery, meter, proof and lights.
    bench.app.tick(false);
    bench.app.tick_done(Instant::now());
    bench.view.status.sample_network(bench.app.plat.as_ref(), true);
    bench.view.status.use_battery_sampler();
    bench.view.status.apply_battery(&bench.app.state, Battery { level: Some(80), is_charging: false });
    bench.view.status.sample_shown(&bench.app, true);
    wait_until(
        || {
            bench.view.status.take_space(&bench.app.state);
            bench.view.status.sd.is_some() && bench.view.status.nand.is_some()
        },
        "background status space",
    );
    assert_eq!(bench.view.status.battery, Some(80));
    bench.view.status.follow(&bench.app);
    meter.sample(&bench.app);
    proof.judge(&bench.app);

    let now = Instant::now();
    let mut shell = TestShell { bench: &bench, now, is_home_allowed: true };
    let input = Input { wakes: false, opens: false, is_any: false };
    let _ = lights.begin_frame(&mut shell, &bench.app.state, (input, now), || {
        Some(Power::LaunchWith(0x0004_0000_0000_1234, Media::Sd, handoff.clone()))
    });
    shell.drop_power(&Power::LaunchWith(0x0004_0000_0000_1234, Media::Sd, handoff));
    wait_until(|| !bench.app.noted_jumps.is_settling(), "noted_jumps take_back");

    // Runtime settings coalescing and async NAND storage open.
    bench.app.update_settings(|settings| settings.is_debug = true);
    let mut with_nand = bench.app.state.settings();
    with_nand.is_nand_on = true;
    bench.app.apply(&with_nand);
    wait_until(
        || {
            bench.app.tick(false);
            bench.app.storages.has_nand()
        },
        "async NAND open",
    );
    let mut without_nand = bench.app.state.settings();
    without_nand.is_nand_on = false;
    bench.app.apply(&without_nand);
    bench.app.tick(false);
    assert!(!bench.app.storages.has_nand());

    tour_tabs(&mut bench, undo_id);

    bench.fake.guard.disarm();
    wait_until(|| !bench.app.is_settling(), "app settling after tour");
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn undo_lock_contention_never_stalls_main_ui_ticks() {
    let mut bench = guarded_bench("nonblocking-undo-lock", |_, _| {});
    bench.app.should_serve = false;
    seed_undo_entry(&bench);
    // Warm up System Settings on the Undo space row.
    open_tab(&mut bench, Tab::System);
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    for _ in 0..undo_space_steps() {
        bench.press(Key::Down);
    }
    bench.screens();
    assert_eq!(bench.app.state.transfer_count(), 0);

    bench.fake.guard.arm();

    let state = bench.app.state.clone();
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(AtomicBool::new(false));
    let entered_bg = entered.clone();
    let release_bg = release.clone();
    let holder = thread::spawn(move || {
        let _lock = state.undo_lock();
        entered_bg.wait();
        while !release_bg.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(5));
        }
    });
    entered.wait();

    // Ticks, undo shrink and Activity forget stay under 50 ms.
    let started = Instant::now();
    bench.app.tick(false);
    bench.view.status.sample_shown(&bench.app, true);
    bench.screens();
    bench.press(Key::A);
    bench.screens();
    for _ in 0..8 {
        bench.press(Key::Up);
    }
    bench.press(Key::A);
    let asked_shrink = has_prompt(&mut bench);
    bench.press(Key::B);
    bench.press(Key::B);

    open_tab(&mut bench, Tab::Activity);
    bench.screens();
    for _ in 0..8 {
        if matches!(&bench.screens().1.body, ui::model::Bottom::JobPanel(panel) if panel.item.as_ref().is_some_and(|item| item.name == "sample.txt"))
        {
            break;
        }
        bench.press(Key::Down);
    }
    bench.press(Key::X);
    bench.screens();
    bench.press(Key::Right);
    bench.press(Key::A);
    let asked_forget = has_prompt(&mut bench);
    bench.press(Key::B);

    open_tab(&mut bench, Tab::Files);
    bench.screens();
    let elapsed = started.elapsed();

    release.store(true, Ordering::Release);
    holder.join().unwrap();
    bench.fake.guard.disarm();

    assert!(asked_shrink, "expected ShrinkUndo prompt from cached snapshot");
    assert!(asked_forget, "expected ForgetUndo prompt from cached snapshot");
    assert!(elapsed < Duration::from_millis(50), "main UI stalled under undo_lock contention: {elapsed:?}");
}

#[test]
fn installer_own_and_expire_cancelled_stay_nonblocking() {
    let bench = guarded_bench("nonblocking-installer", |_, _| {});
    let installer = Installer::start_trusting(
        bench.app.plat.clone(),
        bench.app.sd.clone(),
        bench.app.state.clone(),
        SigningKey([0u8; 32]),
    )
    .unwrap();
    bench.fake.guard.arm();

    // `check_links` uses cached IP without calling `Console::info`.
    let checked = installer.check_links(SAMPLE_LINK).unwrap();
    assert_eq!(checked.len(), 1);
    assert!(checked[0].refused.is_none());
    // `expire_cancelled` wakes the queue without synchronous card work.
    installer.expire_cancelled();

    bench.fake.guard.disarm();
    bench.app.state.begin_closing();
}

#[test]
fn stay_connected_never_runs_on_main_thread() {
    let mut bench = guarded_bench("nonblocking-stay-connected", |_, _| {});
    let _ = own_floor();
    bench.app.should_serve = true;
    bench.fake.guard.arm();

    // Server start and stop call `stay_connected` on Worker::Server.
    bench.app.tick(true);
    wait_until(
        || {
            bench.app.tick(true);
            bench.app.server.is_some() || bench.app.next_start.is_some()
        },
        "server launch outcome",
    );
    let served = bench.app.server.is_some();
    bench.app.toggle();
    wait_until(|| !bench.app.is_settling(), "server stop");

    bench.fake.guard.disarm();
    if served {
        assert_eq!(*bench.fake.stay_connected_calls.locked(), vec![true, false]);
    }
}

#[test]
fn noted_jumps_recovers_from_spawn_refusal_and_flushes_on_shutdown() {
    let mut bench = guarded_bench("nonblocking-noted-jumps", |_, _| {});
    bench.app.should_serve = false;
    let first = Jump { core: 0x0004_0000_0000_1111, at: 10, launches: None, path: "/roms/a.gb".into() };
    let second = Jump { core: 0x0004_0000_0000_2222, at: 11, launches: None, path: "/roms/b.gb".into() };
    started::note(bench.app.sd.as_ref(), first.clone());
    started::note(bench.app.sd.as_ref(), second.clone());
    let first_handoff = Arc::new(Handoff { parameter: Vec::new(), hmac: [0u8; HMAC_BYTES] });
    let second_handoff = Arc::new(Handoff { parameter: Vec::new(), hmac: [0u8; HMAC_BYTES] });
    bench.app.noted_jumps.keep(first_handoff.clone(), first);
    bench.app.noted_jumps.keep(second_handoff.clone(), second);

    bench.fake.guard.arm();
    // Refused spawn keeps the jump until the next tick.
    bench.fake.is_full.store(true, Ordering::Relaxed);
    bench.app.noted_jumps.take_back_off_thread(&bench.app, &Power::LaunchWith(0, Media::Sd, first_handoff));
    assert!(bench.app.noted_jumps.is_settling());
    bench.fake.is_full.store(false, Ordering::Relaxed);
    bench.app.tick(false);
    wait_until(|| !bench.app.noted_jumps.is_settling(), "retried take_back");

    // Shutdown drains any unstarted jump even if threads are full.
    bench.fake.is_full.store(true, Ordering::Relaxed);
    bench.app.noted_jumps.take_back_off_thread(&bench.app, &Power::LaunchWith(0, Media::Sd, second_handoff));
    assert!(bench.app.noted_jumps.is_settling());
    bench.fake.guard.disarm();
    bench.app.shut_down();
    assert!(!bench.app.noted_jumps.is_settling());
}
