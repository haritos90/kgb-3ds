//! Sections, their headings, and the work a cursor follows.

use std::time::Duration;

use lang::Language;

use super::*;
use crate::config::Settings;
use crate::state::{FinishedInstall, FinishedJob, JobEnd, Reach, Versions};

fn named(kind: Kind, name: &str) -> Job {
    Job::new(kind, Subject::Name(name.into()))
}

fn read(state: &State) -> Sections {
    let mut sections = Sections::default();
    sections.read(state);
    sections
}

/// Each line: a heading's section and count, or a job.
fn shape(sections: &Sections) -> Vec<String> {
    let line = |at| match sections.line(at) {
        Some(Line::Heading { section, count }) => format!("{section:?} {count}"),
        Some(Line::Row(Row::Transfer(transfer))) => transfer.job().title(Language::DEFAULT.locale()),
        Some(Line::Row(Row::Finished(finished))) => finished_job(finished).title(Language::DEFAULT.locale()),
        Some(Line::Row(Row::Unfinished(kept))) => format!("kept {}", kept.name),
        None => String::new(),
    };
    (0..sections.length()).map(line).collect()
}

fn installed(name: &str, seconds: u64) -> FinishedInstall {
    FinishedInstall::new(name, 1, Duration::from_secs(seconds), None)
}

#[test]
fn headings_count_their_rows_and_empty_sections_stay_out() {
    let state = State::new(Settings::default());
    assert!(read(&state).is_empty() && read(&state).line(0).is_none());
    let copy = state.begin(named(Kind::Copy, "a"), 1, Reach::Anywhere);
    state.finish_install(installed("d.cia", 1));
    assert_eq!(shape(&read(&state)), ["Active 1", "Copy a", "Done 1", "d.cia"]);
    let (waiting, held) = (state.begin_queued("b.cia", 1), state.queue(named(Kind::Delete, "c"), Reach::Anywhere));
    let sections = read(&state);
    assert_eq!(shape(&sections), ["Active 1", "Copy a", "Queued 2", "b.cia", "Delete c", "Done 1", "d.cia"]);
    assert_eq!(sections.count(Section::Queued), 2);
    assert_eq!(sections.place(4), Some(Place { section: Section::Queued, index: 1, count: 2 }));
    assert_eq!(sections.place(2), None);
    let order: Vec<u32> = sections.transfers().map(|transfer| transfer.id()).collect();
    assert_eq!(order, [copy.transfer.id(), waiting.transfer.id(), held.transfer.id()]);
}

#[test]
fn the_cursor_steps_past_headings_and_wraps() {
    let state = State::new(Settings::default());
    let _running = (state.begin(named(Kind::Copy, "a"), 1, Reach::Anywhere), state.begin_queued("b.cia", 1));
    let _held = state.queue(named(Kind::Delete, "c"), Reach::Anywhere);
    state.finish_install(installed("d.cia", 1));
    let sections = read(&state);
    // Headings on lines 0, 2 and 5.
    assert_eq!([sections.step(1, 1), sections.step(4, 1), sections.step(6, 1)], [3, 6, 1]);
    assert_eq!([sections.step(1, -1), sections.step(3, -1), sections.step(1, 3)], [6, 1, 6]);
    assert_eq!([sections.settle(0), sections.settle(2), sections.settle(5), sections.settle(99)], [1, 3, 6, 6]);
    assert_eq!(Sections::default().step(0, 1), 0);
}

/// The line its job is on now, and that line.
fn follow(sections: &Sections, mark: &mut Option<Mark>, at: usize) -> (usize, String) {
    let at = sections.follow(mark, at);
    (at, shape(sections)[at].clone())
}

#[test]
fn a_queued_install_is_followed_as_it_runs_and_ends() {
    let state = State::new(Settings::default());
    let copy = state.begin(named(Kind::Copy, "x"), 1, Reach::Anywhere);
    let waiting = state.begin_queued("b.cia", 1);
    let sections = read(&state);
    let mut mark = sections.mark(3);
    assert_eq!(follow(&sections, &mut mark, 3), (3, "b.cia".into()));
    // The install slot frees: a new transfer, the same package.
    let running = state.begin_install(None, "b.cia", 1, Versions::default());
    drop(waiting);
    let sections = read(&state);
    assert_eq!(shape(&sections), ["Active 2", "Copy x", "b.cia"]);
    assert_eq!(follow(&sections, &mut mark, 3), (2, "b.cia".into()));
    assert_eq!(mark, sections.mark(2));
    state.finish_install(installed("b.cia", 3));
    drop(running);
    let sections = read(&state);
    assert_eq!(shape(&sections), ["Active 1", "Copy x", "Done 1", "b.cia"]);
    assert_eq!(follow(&sections, &mut mark, 2), (3, "b.cia".into()));
    // Newer rows arrive above; the mark keeps its row.
    copy.end(JobEnd::Done);
    let sections = read(&state);
    assert_eq!(shape(&sections), ["Done 2", "Copy x", "b.cia"]);
    assert_eq!(follow(&sections, &mut mark, 3), (2, "b.cia".into()));
}

#[test]
fn queued_card_work_is_followed_into_its_run_and_its_end() {
    let state = State::new(Settings::default());
    let held = state.queue(named(Kind::Copy, "a"), Reach::Anywhere);
    let mut mark = read(&state).mark(1);
    let queued = mark.clone();
    held.hand_over();
    // Between its row and its run: nowhere, the mark stays.
    assert_eq!(read(&state).follow(&mut mark, 1), 0);
    assert_eq!(mark, queued);
    let run = state.begin(named(Kind::Copy, "a"), 1, Reach::Anywhere);
    let sections = read(&state);
    assert_eq!(follow(&sections, &mut mark, 0), (1, "Copy a".into()));
    assert_eq!(shape(&sections)[0], "Active 1");
    run.end(JobEnd::Cancelled);
    let sections = read(&state);
    assert_eq!(follow(&sections, &mut mark, 1), (1, "Copy a".into()));
    assert_eq!(shape(&sections)[0], "Done 1");
}

#[test]
fn a_finished_row_keeps_the_cursor_when_installed_again() {
    let state = State::new(Settings::default());
    state.finish_install(installed("a.cia", 1));
    state.finish_install(installed("b.cia", 1));
    let sections = read(&state);
    let mut mark = sections.mark(2);
    assert_eq!(follow(&sections, &mut mark, 2), (2, "a.cia".into()));
    // A later install adds a row above; the cursor stays.
    state.finish_install(installed("a.cia", 2));
    assert_eq!(follow(&read(&state), &mut mark, 2), (3, "a.cia".into()));
    // An upload handed on leaves no row: the cursor stays.
    let upload = state.begin(named(Kind::Upload, "c.bin"), 1, Reach::Anywhere);
    let sections = read(&state);
    assert_eq!(follow(&sections, &mut None, 1), (1, "c.bin".into()));
    let mut mark = sections.mark(1);
    upload.hand_over();
    assert_eq!(follow(&read(&state), &mut mark, 1), (1, "a.cia".into()));
    assert_eq!(mark, sections.mark(1));
}

#[test]
fn a_mark_holds_while_its_own_row_or_its_transfers_next_one_is_listed() {
    let state = State::new(Settings::default());
    let copy = state.begin(named(Kind::Copy, "a"), 1, Reach::Anywhere);
    let running = read(&state).mark(1).unwrap();
    assert!(read(&state).holds(&running));
    copy.end(JobEnd::Done);
    assert!(read(&state).holds(&running), "the row it ended as");
    // The same work once more is another row.
    let listed = |number| Listed { number, row: Finished::Install(installed("a.cia", 1)) };
    let mut sections = Sections { done: vec![listed(1)], ..Sections::default() };
    let first = sections.mark(1).unwrap();
    sections.done = vec![listed(2)];
    assert!(!sections.holds(&first));
    state.list_unfinished(kept("e"));
    let download = read(&state).mark(1).unwrap();
    assert!(read(&state).holds(&download));
    state.take_unfinished("e");
    assert!(!read(&state).holds(&download));
}

#[test]
fn finished_rows_alike_in_every_way_are_marked_apart() {
    let state = State::new(Settings::default());
    let made = |path: &str| FinishedJob::done(Job::new(Kind::NewFolder, Subject::Path(path.into())));
    ["/3ds", "/roms", "/3ds"].into_iter().for_each(|path| state.finish_job(made(path)));
    let sections = read(&state);
    let marks: Vec<Mark> = (1..4).map(|at| sections.mark(at).unwrap()).collect();
    assert_ne!(marks[0], marks[2]);
    for (at, mark) in (1..).zip(&marks) {
        assert_eq!(sections.follow(&mut Some(mark.clone()), 0), at);
    }
    // The oldest leaves the full list, its equal stays.
    (0..30).for_each(|_| state.finish_install(installed("a.cia", 1)));
    let sections = read(&state);
    assert_eq!(sections.length(), 33);
    assert!(!sections.holds(&marks[2]) && sections.holds(&marks[0]));
    assert_eq!(sections.follow(&mut Some(marks[0].clone()), 0), 31);
}

fn kept(id: &str) -> Unfinished {
    let link = format!("http://192.168.1.20/{id}.cia");
    Unfinished { id: id.into(), link, name: format!("{id}.cia"), held: 1, total: 2, size: 2, full: None }
}

#[test]
fn unfinished_downloads_lead_the_done_section_and_are_followed() {
    let state = State::new(Settings::default());
    state.finish_install(installed("d.cia", 1));
    state.list_unfinished(kept("e"));
    let mut sections = read(&state);
    assert_eq!(shape(&sections), ["Done 2", "kept e.cia", "d.cia"]);
    let mut mark = sections.mark(2);
    assert_eq!(follow(&sections, &mut mark, 2), (2, "d.cia".into()));
    let mut kept_mark = sections.mark(1);
    state.list_unfinished(kept("f"));
    sections.read(&state);
    assert_eq!(shape(&sections), ["Done 3", "kept f.cia", "kept e.cia", "d.cia"]);
    assert_eq!(follow(&sections, &mut kept_mark, 1), (2, "kept e.cia".into()));
    assert_eq!(follow(&sections, &mut mark, 2), (3, "d.cia".into()));
}

#[test]
fn done_number_helpers_track_upper_lines_and_new_finished_rows() {
    let state = State::new(Settings::default());
    let copy = state.begin(named(Kind::Copy, "a"), 1, Reach::Anywhere);
    let _queued = state.begin_queued("b.cia", 1);
    let sections = read(&state);
    assert_eq!((sections.upper_lines(), sections.done_top_number(), sections.unfinished_count()), (4, None, 0));
    copy.end(JobEnd::Done);
    state.finish_install(installed("c.cia", 1));
    let sections = read(&state);
    let top = sections.done_top_number().unwrap();
    let above: Vec<u32> = sections.done_numbers_above(0).collect();
    assert_eq!(above, [top, top - 1]);
    assert_eq!(sections.done_numbers_above(top - 1).collect::<Vec<_>>(), [top]);
    assert_eq!(sections.done_number(sections.upper_lines() + 1), Some(top));
    let (num, line, _) = sections.finished_since(0, &named(Kind::Copy, "a")).unwrap();
    assert_eq!((num, line), (top - 1, sections.upper_lines() + 2));
    assert!(sections.finished_since(top - 1, &named(Kind::Copy, "a")).is_none());
    assert!(sections.finished_by_number(num).is_some());
}

#[test]
fn done_number_ignores_active_queued_headings_and_unfinished_lines() {
    let state = State::new(Settings::default());
    let _active = state.begin(named(Kind::Copy, "a"), 1, Reach::Anywhere);
    let _queued = state.begin_queued("b.cia", 1);
    state.finish_install(installed("c.cia", 1));
    state.finish_install(installed("d.cia", 1));
    let sections = read(&state);
    // Active, Queued, then Done lines with headings.
    let top = sections.done_top_number().unwrap();
    assert_eq!(sections.done_number(0), None);
    assert_eq!(sections.done_number(1), None);
    assert_eq!(sections.done_number(2), None);
    assert_eq!(sections.done_number(3), None);
    assert_eq!(sections.done_number(4), None);
    assert_eq!(sections.done_number(5), Some(top));
    assert_eq!(sections.done_number(6), Some(top - 1));

    // Unfinished downloads sit ahead of finished rows inside Done.
    state.list_unfinished(kept("e"));
    let sections = read(&state);
    assert_eq!(sections.done_number(1), None);
    assert_eq!(sections.done_number(3), None);
    assert_eq!(sections.done_number(5), None);
    assert_eq!(sections.done_number(6), Some(top));
    assert_eq!(sections.done_number(7), Some(top - 1));
}
