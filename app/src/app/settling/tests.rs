//! Each piece of work that closing waits for.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::Ordering;
use std::sync::mpsc::channel;
use std::thread;
use std::time::Instant;

use server::config::{Settings, UndoSpace, WebTheme};
use server::emu::GlobalDefault;
use server::emu::prefs::Prefs;
use server::platform::Fs;
use server::roms;
use server::state::{Finished, Job, JobEnd, Kind, Reach, State, Subject, UploadTag};
use server::titles::started::Jump;

use crate::period::CLOSE_WAIT;
use crate::tests::{Bench, SlowFs, answered, wait_until};
use crate::whole::FsExt;

/// Opens NAND, after the settings found no thread.
fn open_nand(bench: &mut Bench) {
    bench.fake.is_full.store(true, Ordering::Relaxed);
    bench.app.apply(&Settings { is_debug: true, is_nand_on: true, ..answered() });
    bench.fake.is_full.store(false, Ordering::Relaxed);
    bench.app.settle();
}

/// Removes what a cancelled upload left.
fn remove_part(bench: &mut Bench) {
    let (part, app) = ("/.a.bin.kgb-part", &bench.app);
    app.sd.write_all(part, b"partial").unwrap();
    let claim = app.state.claim("/a.bin", None, false).unwrap();
    claim.hold_part(100, IpAddr::V4(Ipv4Addr::LOCALHOST), UploadTag::Chosen("tok".into()), Some(part.into()));
    drop(claim);
    app.state.cancel_all();
    app.reap_abandoned();
}

fn take_start_back(bench: &mut Bench) {
    let jump = Jump { core: 0x0004_0000_0000_1111, at: 10, launches: None, path: "/roms/a.gb".into() };
    bench.app.noted_jumps.enqueue_take_back(&bench.app, jump);
}

fn start_server(bench: &mut Bench) {
    bench.app.state.edit_settings(|settings| settings.port = 0);
    bench.app.start();
}

fn save_emu_prefs(bench: &mut Bench) {
    let mut prefs = Prefs::default();
    prefs.global = GlobalDefault::RomFolder;
    bench.app.emu_prefs.apply(&bench.app, prefs);
}

type Start = fn(&mut Bench);

const WORKS: [(&str, Start); 8] = [
    ("settings", |bench| bench.app.update_settings(|settings| settings.web_theme = WebTheme::ALL[1])),
    ("emu_prefs", save_emu_prefs),
    ("server", start_server),
    ("update", |bench| bench.app.delete_update()),
    ("stores", |bench| bench.app.tick_homebrew(false, Instant::now())),
    ("nand", open_nand),
    ("start", take_start_back),
    ("part", remove_part),
];

#[test]
fn emu_prefs_save_counts_as_work_until_it_ends() {
    let mut bench = Bench::new("at-work-emu-prefs", Some(&answered()));
    bench.app.should_serve = false;
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    assert!(!bench.app.is_at_work(), "before");
    let held = bench.fake.lane_pause.hold();
    save_emu_prefs(&mut bench);
    assert!(bench.app.is_at_work(), "while saving");
    drop(held);
    wait_until(|| !bench.app.is_settling(), "emu_prefs");
    assert!(!bench.app.is_at_work(), "after");
}

#[test]
fn every_kind_of_short_work_counts_until_it_ends() {
    for (name, start) in WORKS {
        let mut bench = Bench::new(&format!("at-work-{name}"), Some(&answered()));
        bench.app.should_serve = false;
        bench.fake.workers_apart.store(true, Ordering::Relaxed);
        assert!(!bench.app.is_at_work(), "{name}: before");
        let held = bench.fake.lane_pause.hold();
        start(&mut bench);
        assert!(bench.app.is_at_work(), "{name}");
        drop(held);
        wait_until(|| !bench.app.is_settling(), name);
        assert!(!bench.app.is_at_work(), "{name}: after");
        assert!(bench.app.next_start.is_none(), "{name}: {:?}", bench.app.note);
    }
}

#[test]
fn a_writing_job_counts_and_an_open_page_only_as_the_app_closes() {
    let mut bench = Bench::new("at-work-job", Some(&answered()));
    bench.app.should_serve = false;
    let job = bench.app.state.begin(Job::new(Kind::Copy, Subject::Name("a".into())), 9, Reach::Anywhere);
    assert!(bench.app.is_at_work());
    drop(job);
    bench.app.state.connection_opened();
    assert!(!bench.app.is_at_work() && bench.app.is_settling());
    bench.app.state.connection_closed();
    assert!(!bench.app.is_settling());
}

#[test]
fn an_uninstall_holds_closing_until_it_ends() {
    let mut bench = Bench::new("at-work-uninstall", Some(&answered()));
    bench.app.should_serve = false;
    let uninstall = bench.app.state.begin(Job::new(Kind::Uninstall, Subject::Title("Game".into())), 1, Reach::Anywhere);
    assert!(bench.app.is_at_work() && bench.app.is_settling());
    uninstall.transfer.cancel();
    assert!(bench.app.is_at_work() && bench.app.is_settling());
    drop(uninstall);
    assert!(!bench.app.is_at_work() && !bench.app.is_settling());
}

/// Reloads persisted finished rows from `sd` after closing.
fn saved_rows(sd: &dyn Fs) -> Vec<(Kind, JobEnd)> {
    let next = State::new(Settings::default());
    next.restore_finished(sd, false);
    let row = |item: Finished| match item {
        Finished::Job(ended) => Some((ended.job.kind, ended.end)),
        Finished::Install(_) => None,
    };
    next.finished().into_iter().filter_map(row).collect()
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_cancelled_rom_uninstall_settles_at_once_and_saves_cancelled() {
    let settings = Settings { undo_space: UndoSpace::OFF, ..answered() };
    let mut bench = Bench::new("settle-rom-cancel", Some(&settings));
    bench.app.should_serve = false;
    bench.app.state.serve_card_reads();
    bench.app.sd.mkdirs("/gba").unwrap();
    for path in ["/gba/One.gba", "/gba/Two.gba"] {
        bench.app.sd.write_all(path, b"romdata").unwrap();
    }
    let slow = SlowFs::new(bench.app.sd.clone());
    slow.remove_gate.close();
    let files = [
        roms::Removal { path: "/gba/One.gba".into(), size: 7 },
        roms::Removal { path: "/gba/Two.gba".into(), size: 7 },
    ];
    let (state, fs) = (bench.app.state.clone(), slow.clone());
    let (tells, told) = channel();
    thread::scope(|scope| {
        scope.spawn(move || tells.send(roms::remove_all(fs.as_ref(), &state, "Game", &files, &[], false)).unwrap());
        wait_until(|| slow.remove_gate.calls() == 1, "uninstall never started removing");
        assert!(bench.app.is_at_work() && bench.app.is_settling());
        bench.app.shut_down();
        slow.remove_gate.release();
        let outcome = told.recv_timeout(CLOSE_WAIT);
        if outcome.is_err() {
            bench.app.state.card_read_done(bench.app.state.card_read_asked().unwrap_or_default());
        }
        outcome.expect("cancelled uninstall waited on card read").unwrap();
    });
    assert!(!bench.app.is_at_work() && !bench.app.is_settling());
    assert!(bench.app.sd.stat("/gba/Two.gba").is_ok());
    bench.app.state.save_finished(bench.app.sd.as_ref(), true).unwrap();
    assert_eq!(saved_rows(bench.app.sd.as_ref()), [(Kind::Uninstall, JobEnd::Cancelled)]);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn a_rom_uninstall_waiting_for_the_list_wakes_on_shut_down() {
    let settings = Settings { undo_space: UndoSpace::OFF, ..answered() };
    let mut bench = Bench::new("settle-rom-listed", Some(&settings));
    bench.app.should_serve = false;
    bench.app.state.serve_card_reads();
    bench.app.sd.mkdirs("/gba").unwrap();
    bench.app.sd.write_all("/gba/One.gba", b"romdata").unwrap();
    let files = [roms::Removal { path: "/gba/One.gba".into(), size: 7 }];
    let (state, fs) = (bench.app.state.clone(), bench.app.sd.clone());
    let (tells, told) = channel();
    thread::scope(|scope| {
        scope.spawn(move || tells.send(roms::remove_all(fs.as_ref(), &state, "Game", &files, &[], false)).unwrap());
        wait_until(|| bench.app.state.card_read_asked().is_some(), "uninstall never waited for card read");
        assert!(bench.app.is_at_work() && bench.app.is_settling());
        bench.app.shut_down();
        let outcome = told.recv_timeout(CLOSE_WAIT);
        if outcome.is_err() {
            bench.app.state.card_read_done(bench.app.state.card_read_asked().unwrap_or_default());
        }
        outcome.expect("parked uninstall never woke on shut_down").unwrap();
    });
    assert!(!bench.app.is_at_work() && !bench.app.is_settling());
    bench.app.state.save_finished(bench.app.sd.as_ref(), true).unwrap();
    assert_eq!(saved_rows(bench.app.sd.as_ref()), [(Kind::Uninstall, JobEnd::Cancelled)]);
}
