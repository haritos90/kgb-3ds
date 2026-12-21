//! The Done list across two runs of the app.

use std::time::Instant;

use server::failure::Failure;
use server::period::DONE_LIST_STILL;
use server::state::{Finished, Job, JobEnd, Kind, Reach, Subject};
use server::storage::DONE_FILE;
use server::undo::{Item, note_moves};

use super::restore;
use crate::tests::{Bench, card};

/// Ends an upload of `path` as a row.
fn upload(bench: &Bench, path: &str) {
    bench.app.state.begin(Job::new(Kind::Upload, Subject::Path(path.into())), 10, Reach::Anywhere).end(JobEnd::Done);
}

/// The paths of the rows that are jobs, oldest first.
fn paths(bench: &Bench) -> Vec<String> {
    let path = |row: Finished| match row {
        Finished::Job(ended) => ended.job.path().map(str::to_string),
        Finished::Install(install) => Some(install.name),
    };
    bench.app.state.finished().into_iter().filter_map(path).collect()
}

#[test]
fn the_next_run_lists_the_rows_of_the_last_before_its_own() {
    let sd = card("done-restart");
    let first = Bench::on(sd.clone());
    upload(&first, "/a.bin");
    upload(&first, "/b.bin");
    first.app.keep_done();
    let second = Bench::on(sd);
    assert!(paths(&second).is_empty());
    restore(&second.app);
    upload(&second, "/c.bin");
    assert_eq!(paths(&second), ["/a.bin", "/b.bin", "/c.bin"]);
}

#[test]
fn a_job_cut_off_at_exit_is_an_interrupted_row_next_run() {
    let sd = card("done-cut");
    let first = Bench::on(sd.clone());
    upload(&first, "/a.bin");
    let running =
        first.app.state.begin(Job::new(Kind::Download, Subject::Path("/big.iso".into())), 100, Reach::Anywhere);
    first.app.keep_done();
    drop(running);
    let second = Bench::on(sd);
    restore(&second.app);
    let ends: Vec<JobEnd> = second
        .app
        .state
        .finished()
        .into_iter()
        .filter_map(|row| if let Finished::Job(ended) = row { Some(ended.end) } else { None })
        .collect();
    assert_eq!(ends, [JobEnd::Done, JobEnd::Failed(Failure::Interrupted.into())]);
    assert_eq!(paths(&second), ["/a.bin", "/big.iso"]);
}

#[test]
fn a_burst_waits_for_stillness_then_writes_and_a_still_list_writes_no_more() {
    let sd = card("done-burst");
    let bench = Bench::on(sd.clone());
    let mut now = Instant::now();
    for at in 0..200 {
        upload(&bench, &format!("/file-{at}.bin"));
        now += std::time::Duration::from_millis(40);
        bench.app.tick_done(now);
    }
    assert!(sd.stat(DONE_FILE).is_err(), "nothing is written while files keep ending");
    for _ in 0..4 {
        now += DONE_LIST_STILL / 2;
        bench.app.tick_done(now);
    }
    assert!(sd.stat(DONE_FILE).is_ok());
    sd.remove_file(DONE_FILE).unwrap();
    for _ in 0..20 {
        now += DONE_LIST_STILL;
        bench.app.tick_done(now);
    }
    assert!(sd.stat(DONE_FILE).is_err(), "an unchanged list is not written again");
}

#[test]
fn a_restored_row_offers_undo_only_while_its_entry_is_kept() {
    let sd = card("done-undo");
    let first = Bench::on(sd.clone());
    let moved = vec![Item::moved("/a.txt", "/b.txt", false)];
    let kept = note_moves(sd.as_ref(), &first.app.state, moved, None).unwrap().unwrap();
    for id in [kept, kept + 40] {
        let job = first.app.state.begin(Job::new(Kind::Move, Subject::Items(1)), 1, Reach::Anywhere);
        job.transfer.set_undo(id);
        job.end(JobEnd::Done);
    }
    first.app.keep_done();
    let second = Bench::on(sd);
    restore(&second.app);
    assert_eq!(second.app.state.finished_undos(), [kept, kept + 40]);
    crate::undo::sweep(&second.app);
    assert_eq!(second.app.state.finished_undos(), [kept]);
}
