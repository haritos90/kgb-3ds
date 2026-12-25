//! Console work in NAND when its lock or access ends.

use server::config::Settings;
use server::failure::Failure;
use server::state::{Active, Finished, Job, JobEnd, Kind, Note, Reach, Subject};

use super::*;
use crate::tests::wait_until;

const NAMES: [&str; 2] = ["a", "b"];

/// NAND unlocked, and files to copy on the card.
fn unlocked(name: &str) -> Bench {
    let bench = in_nand_at(name, FOLDER);
    bench.app.sd.mkdirs("/from").unwrap();
    for name in NAMES {
        bench.app.sd.write_all(&paths::join("/from", name), b"data").unwrap();
    }
    bench.app.state.unlock_nand(Instant::now());
    bench
}

/// A job that others wait behind.
fn long_job(bench: &Bench) -> Active {
    let long = bench.app.state.begin(Job::new(Kind::Delete, Subject::Name("big.cci".into())), 0, Reach::Console);
    long.transfer.set_long(true);
    long
}

/// Copies `sources` into `target` as someone at the console confirms.
fn copy(bench: &mut Bench, sources: &[&str], target: &str) {
    let sources = sources.iter().map(|source| (*source).to_string()).collect();
    let copy = Change::Copy { sources, target: target.into(), on_clash: OnClash::Fail };
    bench.nav.ask = bench.nav.files.after_warning(&bench.app, copy);
    assert!(bench.nav.ask.is_none(), "unlocked: nothing is asked");
}

fn switch(bench: &Bench, is_on: bool) {
    bench.app.state.edit_settings(|settings| settings.is_nand_on = is_on);
}

/// How each job ended, oldest first.
fn ends(bench: &Bench) -> Vec<JobEnd> {
    let end = |row| if let Finished::Job(job) = row { job.end } else { panic!("an install") };
    bench.app.state.finished().into_iter().map(end).collect()
}

#[test]
fn work_waiting_to_reach_nand_is_dropped_and_says_so_once_nand_access_goes_off() {
    for is_on_again in [false, true] {
        let mut bench = unlocked("waiting-off");
        let long = long_job(&bench);
        copy(&mut bench, &["/from/a"], FOLDER);
        let into = bench.app.state.transfers()[1].job().clone();
        let inside = paths::join(FOLDER, "inside.bin");
        bench.app.storages.with_nand_writes().write_all(&inside, b"kept").unwrap();
        copy(&mut bench, &[&inside], "/");
        copy(&mut bench, &["/from/b"], "/");
        switch(&bench, false);
        if is_on_again {
            switch(&bench, true);
        }
        bench.nav.files.pump(&bench.app);
        let dropped = JobEnd::Dropped(Failure::NandOff.into());
        assert_eq!(ends(&bench), [dropped.clone(), dropped], "ended before their turn");
        let told = Note::queued_dropped(&into, Failure::NandOff);
        assert!(bench.app.state.with_log_since(0, |mut since| since.lines.any(|line| line.note == told)));
        drop(long);
        bench.nav.files.pump(&bench.app);
        assert!(!is_there(&bench, FOLDER, "a") && bench.app.sd.stat("/inside.bin").is_err());
        assert!(bench.app.sd.stat("/b").is_ok(), "the card's own copy ran");
    }
}

#[test]
fn a_confirmed_change_runs_in_its_turn_after_the_keys_time_and_after_a_sleep() {
    let ends: [fn(&Bench); 2] = [
        |bench| bench.app.state.unlock_nand(Instant::now().checked_sub(NAND_UNLOCK).unwrap()),
        // As waking does.
        |bench| bench.app.state.lock_nand(),
    ];
    for end in ends {
        let mut bench = unlocked("waiting-over");
        let long = long_job(&bench);
        copy(&mut bench, &["/from/a"], FOLDER);
        end(&bench);
        assert!(!bench.app.state.is_nand_unlocked(Instant::now()));
        drop(long);
        bench.nav.files.pump(&bench.app);
        assert!(is_there(&bench, FOLDER, "a"));
        make(&mut bench, FOLDER, "c");
        assert_eq!(asked(&mut bench).reason, unlocks(), "the next change asks");
    }
}

#[test]
fn a_copy_begun_in_nand_finishes_though_nand_access_goes_off() {
    let mut bench = unlocked("waiting-begun");
    let nand = bench.app.storages.clone();
    let slow = SlowFs::new(Arc::new(nand.with_nand_writes()));
    bench.app.storages = Arc::new(Storages::new(bench.app.sd.clone()).with_nand(Some(slow.clone()), None));
    bench.fake.workers_apart.store(true, Ordering::Relaxed);
    slow.write_gate.close();
    copy(&mut bench, &["/from/a", "/from/b"], FOLDER);
    wait_until(|| slow.write_gate.calls() == 1, "the copy never began");
    let off = Settings { is_nand_on: false, ..bench.app.state.settings() };
    bench.app.apply(&off);
    bench.nav.files.pump(&bench.app);
    slow.write_gate.release();
    let is_whole = || NAMES.iter().all(|name| nand.stat(&paths::join(FOLDER, name)).is_ok());
    wait_until(is_whole, "half a copy");
    wait_until(|| ends(&bench) == [JobEnd::Done], "never ended");
}

#[test]
fn a_package_waiting_in_nand_is_dropped_though_access_is_on_again() {
    let mut bench = unlocked("waiting-package");
    let long = long_job(&bench);
    let (inside, card) = (paths::join(FOLDER, "in.cia"), "/from/a.cia".to_string());
    bench.app.storages.with_nand_writes().write_all(&inside, b"data").unwrap();
    bench.app.sd.write_all(&card, b"data").unwrap();
    let install = Change::Install { paths: vec![inside, card], deletes_source: false };
    assert!(bench.nav.files.start(&bench.app, install).is_none());
    switch(&bench, false);
    switch(&bench, true);
    bench.nav.files.pump(&bench.app);
    let waiting: Vec<Job> = bench.app.state.transfers()[1..].iter().map(|row| row.job().clone()).collect();
    assert_eq!(waiting, [Job::new(Kind::Install, Subject::Name("a.cia".into()))], "the card's own waits on");
    assert!(ends(&bench).contains(&JobEnd::Dropped(Failure::NandOff.into())));
    drop(long);
}
