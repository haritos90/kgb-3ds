//! Runtime enforcement that the main UI thread never blocks.

mod added;
mod listed_program;
mod tour;

use std::io;
use std::net::Ipv4Addr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Instant;

use server::card::dirs;
use server::config::registry::LIST;
use server::failure::Failure;
use server::host::HostFs;
use server::install::Installer;
use server::lock::LockExt;
use server::platform::{Console, Fs, HMAC_BYTES, Handoff, Media, Power, Space};
use server::signature::Key as SigningKey;
use server::state::{FinishedJob, Job, JobEnd, Kind, Reach, Subject};
use server::storage::{GAMES_FILE, LAST_LINKS_FILE, NET_FILE};
use server::time::Formats;
use server::titles::started::{self, Jump};
use server::toast::Toast;
use server::undo::{self, Deleting, Item};
use ui::model::{Bottom, JobLine, Key, Tab, Touch};

use super::bench::root;
use super::{Bench, Fake, GuardedFs, MainThreadGuard, answered, card, game_row, games_signer, games_site};
use crate::lights::{Input, Lights, Shell};
use crate::meter::Meter;
use crate::nav::tests::answer;
use crate::platform::{Battery, Platform};
use crate::tests::{Pause, wait_until};
use crate::trial::Proof;
use crate::whole::FsExt;

const SAMPLE_LINK: &str = "https://files.example.com/packages/sample.cia";

/// Minimal `Shell` forwarding `drop_power` off the screen thread.
struct TestShell<'a> {
    bench: &'a Bench,
    now: Instant,
}

impl Shell for TestShell<'_> {
    fn order_light(&mut self, _is_on: bool) {}

    fn take_light_answer(&mut self) -> Option<io::Result<()>> {
        Some(Ok(()))
    }

    fn is_lid_open(&mut self, _now: Instant) -> bool {
        true
    }

    fn refresh_lid(&mut self) {}

    fn guard_home(&mut self, _is_busy: bool) {}

    fn set_sleep_allowed(&mut self, _is_on: bool) {}

    fn is_jump_asked(&self) -> bool {
        false
    }

    fn take_home_rejected(&mut self) -> bool {
        false
    }

    fn jump(&mut self) -> bool {
        true
    }

    fn say_jump_waits(&mut self) {}

    fn relit(&mut self) {}

    fn dim(&mut self, _share: u32) {}

    fn now(&self) -> Instant {
        self.now
    }

    fn drop_power(&mut self, action: &Power) {
        self.bench.app.noted_jumps.take_back_off_thread(&self.bench.app, action);
    }

    fn check_power(&self, action: &Power) -> Option<Result<(), Failure>> {
        self.bench.app.plat.listing().check_power_now(action)
    }

    fn say_not_started(&mut self, why: Failure) {
        self.bench.app.refusals.because(Toast::NotStarted, why);
    }

    fn holds_text(&self) -> bool {
        self.bench.nav.holds_text()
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
        let games = ["Amber Hollow", "Brass Lantern"].map(|name| game_row(name, name.len() as u64, "Owlfeather"));
        sd.write_all(GAMES_FILE, &games_site(&games.concat(), &games_signer()).last().unwrap().1).unwrap();
        tour::stock_store(sd, fake);
        sd.write_all(LAST_LINKS_FILE, format!("{SAMPLE_LINK}\n").as_bytes()).unwrap();
        sd.write_all(NET_FILE, b"bad").unwrap();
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
    let mut lights = Lights::starting(Instant::now());
    let mut meter = Meter::default();

    // Startup finished; arm guards for the full UI tour.
    bench.fake.guard.arm();

    // Core tick, status space/battery, meter, proof and lights.
    let mut proof = Proof::begin(&bench.app);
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
    proof.follow(&mut bench.app, Instant::now());

    let now = Instant::now();
    let mut shell = TestShell { bench: &bench, now };
    let input = Input { wakes: false, opens: false, is_any: false };
    let _ = lights.begin_frame(&mut shell, &bench.app.state, (input, now), || {
        Some(Power::LaunchWith(0x0004_0000_0000_1234, Media::Sd, handoff.clone()))
    });
    shell.drop_power(&Power::LaunchWith(0x0004_0000_0000_1234, Media::Sd, handoff));
    wait_until(|| !bench.app.noted_jumps.is_settling(), "noted_jumps take_back");
    // The launch was dropped, so the app stays open.
    bench.app.state.reopen();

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

    tour::tour_tabs(&mut bench, undo_id);

    bench.fake.guard.disarm();
    wait_until(|| !bench.app.is_settling(), "app settling after tour");
    wait_until(|| bench.app.sd.stat(NET_FILE).is_err(), "removal of the kept verdict");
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
    let pause = Pause::default();
    let held = pause.hold();
    let locked = pause.clone();
    let holder = thread::spawn(move || {
        let _lock = state.undo_lock();
        locked.pass();
    });
    wait_until(|| pause.is_reached(), "undo lock");

    // Ticks, undo shrink and forgetting never wait for the lock.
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

    open_tab(&mut bench, Tab::Home);
    for _ in 0..8 {
        bench.press(Key::Down);
        let Bottom::Home(home) = bench.screens().1.body else { panic!("not the first tab") };
        if home.jobs.lines.iter().any(|line| matches!(line, JobLine::Open(open) if open.row.name == "sample.txt")) {
            break;
        }
    }
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::Right);
    answer(&mut bench, Key::A);
    let asked_forget = has_prompt(&mut bench);
    bench.press(Key::B);

    open_tab(&mut bench, Tab::Files);
    bench.screens();

    drop(held);
    holder.join().unwrap();
    bench.fake.guard.disarm();

    assert!(asked_shrink, "expected ShrinkUndo prompt from cached snapshot");
    assert!(asked_forget, "expected ForgetUndo prompt from cached snapshot");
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
    bench.app.state.edit_settings(|settings| settings.port = 0);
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
    let port = bench.app.server.as_ref().expect("server started").port();
    assert!(port >= 1024, "bound privileged port {port}");
    bench.app.toggle();
    wait_until(|| !bench.app.is_settling(), "server stop");
    wait_until(|| bench.fake.stay_connected_calls.locked().len() > 1, "the stop's own call");

    bench.fake.guard.disarm();
    assert_eq!(*bench.fake.stay_connected_calls.locked(), vec![true, false]);
}

/// A bench whose server runs while no thread is free.
fn crowded_server(name: &str) -> Bench {
    let mut bench = guarded_bench(name, |_, _| {});
    bench.app.state.edit_settings(|settings| settings.port = 0);
    bench.app.should_serve = true;
    bench.app.tick(true);
    wait_until(
        || {
            bench.app.tick(true);
            bench.app.server.is_some() || bench.app.next_start.is_some()
        },
        "the server",
    );
    let port = bench.app.server.as_ref().expect("server started").port();
    assert!(port >= 1024, "bound privileged port {port}");
    bench.fake.is_full.store(true, Ordering::Relaxed);
    bench
}

/// Cleared only by the thread that waited for its end.
fn is_listening(bench: &Bench) -> bool {
    bench.app.state.listening().is_some()
}

#[test]
fn a_stopped_server_that_finds_no_thread_waits_for_one() {
    let mut bench = crowded_server("nonblocking-stop-crowded");
    bench.fake.guard.arm();
    bench.app.toggle();
    assert!(bench.app.server.is_none() && is_listening(&bench), "the screen thread waited for its end");
    assert!(bench.app.is_settling());
    bench.app.toggle();
    bench.app.tick(true);
    assert!(bench.app.next_start.is_none() && is_listening(&bench), "another start was tried before its end");
    bench.app.toggle();
    let locale = ui::Language::DEFAULT.locale();
    let told = bench
        .app
        .state
        .with_log_since(0, |fresh| fresh.lines.filter(|line| line.text(locale).starts_with("START server: ")).count());
    assert_eq!(told, 1, "the log tells it once");
    bench.fake.is_full.store(false, Ordering::Relaxed);
    wait_until(|| !bench.app.is_settling(), "the server's end");
    bench.fake.guard.disarm();
    assert!(!is_listening(&bench));
    assert_eq!(*bench.fake.stay_connected_calls.locked(), vec![true, false]);
}

#[test]
fn closing_lets_the_server_go_though_no_thread_is_free() {
    let mut bench = crowded_server("nonblocking-close-crowded");
    bench.app.shut_down();
    assert!(!is_listening(&bench));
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
