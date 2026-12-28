//! Each piece of work that closing waits for.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::Ordering;
use std::time::Instant;

use server::config::{Settings, WebTheme};
use server::state::{Job, Kind, Reach, Subject, UploadTag};
use server::titles::started::Jump;

use crate::tests::{Bench, answered, wait_until};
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

type Start = fn(&mut Bench);

const WORKS: [(&str, Start); 7] = [
    ("settings", |bench| bench.app.update_settings(|settings| settings.web_theme = WebTheme::ALL[1])),
    ("server", start_server),
    ("update", |bench| bench.app.delete_update()),
    ("stores", |bench| bench.app.tick_homebrew(false, Instant::now())),
    ("nand", open_nand),
    ("start", take_start_back),
    ("part", remove_part),
];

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
