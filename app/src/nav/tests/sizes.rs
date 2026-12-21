//! Activity's rows carry the size of what they move.

use server::config::Check;
use server::state::{Job, JobEnd, Kind, Reach, Subject};
use ui::model::{JobLine, JobRow, RowSize, Tab, Top};

use super::on;
use crate::tests::Bench;

/// The rows Activity lists, by name.
fn rows(bench: &mut Bench) -> Vec<JobRow> {
    let (top, _) = bench.screens();
    let Top::Jobs(list) = top.body else { panic!("not the job list") };
    list.rows.rows.into_iter().filter_map(|line| if let JobLine::Job(row) = line { Some(row) } else { None }).collect()
}

fn row<'a>(rows: &'a [JobRow], name: &str) -> &'a JobRow {
    rows.iter().find(|row| row.name == name).unwrap_or_else(|| panic!("no row {name}"))
}

#[test]
fn a_running_row_shows_done_of_the_whole_and_a_waiting_row_the_whole() {
    let mut bench = on("row-sizes-running", Tab::Activity);
    let state = &bench.app.state;
    let copy = state.begin(Job::new(Kind::Copy, Subject::Path("/music/Albums.zip".into())), 4096, Reach::Anywhere);
    copy.transfer.add_done(1024);
    let unknown = state.begin(Job::new(Kind::Download, Subject::Path("/video.mp4".into())), 0, Reach::Anywhere);
    unknown.transfer.add_done(2048);
    let waiting = state.begin_queued("Pocket Garden.cia", 8192);
    let rows = rows(&mut bench);
    let copied = row(&rows, "Albums.zip");
    assert_eq!((copied.size, copied.done, copied.total), (RowSize::Progress, 1024, 4096));
    let streaming = row(&rows, "video.mp4");
    assert_eq!((streaming.size, streaming.done, streaming.total), (RowSize::Progress, 2048, 0));
    assert!(streaming.note.is_empty(), "the size is not said twice: {:?}", streaming.note);
    let queued = row(&rows, "Pocket Garden.cia");
    assert_eq!((queued.size, queued.total), (RowSize::Whole, 8192));
    drop((copy, unknown, waiting));
}

#[test]
fn a_job_that_counts_items_or_steps_shows_no_size() {
    let mut bench = on("row-sizes-items", Tab::Activity);
    let state = &bench.app.state;
    let delete = state.begin(Job::new(Kind::Delete, Subject::Path("/old/Photos".into())), 3, Reach::Anywhere);
    delete.transfer.set_counts_items(true);
    delete.transfer.add_done(1);
    let check = state.begin(Job::new(Kind::Check, Subject::Check(Check::App)), 2, Reach::Anywhere);
    let rows = rows(&mut bench);
    assert_eq!(row(&rows, "Photos").size, RowSize::None);
    assert!(rows.iter().filter(|row| row.kind == ui::model::Kind::Check).all(|row| row.size == RowSize::None));
    drop((delete, check));
}

#[test]
fn a_finished_row_shows_the_whole_when_it_moved_bytes() {
    let mut bench = on("row-sizes-done", Tab::Activity);
    let state = &bench.app.state;
    let copy = state.begin(Job::new(Kind::Copy, Subject::Path("/a/Backup.zip".into())), 5000, Reach::Anywhere);
    copy.transfer.add_done(5000);
    copy.end(JobEnd::Done);
    let delete = state.begin(Job::new(Kind::Delete, Subject::Path("/a/Notes".into())), 4, Reach::Anywhere);
    delete.transfer.set_counts_items(true);
    delete.end(JobEnd::Done);
    let rows = rows(&mut bench);
    let copied = row(&rows, "Backup.zip");
    assert_eq!((copied.size, copied.total), (RowSize::Whole, 5000));
    assert_eq!(row(&rows, "Notes").size, RowSize::None);
}
