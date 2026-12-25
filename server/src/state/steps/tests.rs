//! A running share is never whole and never goes back.

use std::sync::Arc;
use std::time::Instant;

use super::*;
use crate::config::Settings;
use crate::state::{Active, Job, Kind, Reach, State, Subject, Versions};
use crate::tests::waiting::wait_until;

fn install(state: &Arc<State>) -> Active {
    state.begin_install(None, "Sample", 0, Versions::default())
}

fn leg(kind: StepKind, at: u8, of: u8, is_last: bool) -> Leg {
    Leg { kind, at, of, is_last }
}

/// Counts `parts` of 100, and each share told.
fn counted(row: &Transfer, parts: usize) -> Vec<Option<u8>> {
    row.add_total(100);
    (0..parts).map(|_| (row.add(100 / parts), row.share()).1).collect()
}

/// Counts half of 100, some time into the step.
fn half(row: &Transfer) {
    let begun = Instant::now();
    wait_until(|| Instant::now() > begun, "the clock");
    row.add_total(100);
    row.add(50);
}

#[test]
fn a_running_job_never_says_it_is_whole() {
    let state = State::new(Settings::default());
    for kind in [Kind::Upload, Kind::Download, Kind::Install, Kind::Copy, Kind::Delete, Kind::Hash] {
        let job = state.begin(Job::new(kind, Subject::Name("a".into())), 200, Reach::Anywhere);
        assert_eq!(job.transfer.share(), Some(0), "{kind:?}");
        job.transfer.add(100);
        assert_eq!(job.transfer.share(), Some(50), "{kind:?}");
        job.transfer.add(100);
        assert_eq!(job.transfer.share(), Some(99), "{kind:?}");
    }
    let unknown = state.begin(Kind::Download.into(), 0, Reach::Anywhere);
    unknown.transfer.add(100);
    assert_eq!(unknown.transfer.share(), None, "no total, no share");
}

#[test]
fn a_scan_that_finds_more_as_it_goes_tells_no_share() {
    let state = State::new(Settings::default());
    let scan = state.scan_pass();
    scan.transfer.add_total(3);
    scan.transfer.add(3);
    assert_eq!(scan.transfer.share(), None);
}

#[test]
fn each_step_counts_its_own_share_and_the_row_keeps_every_byte() {
    let state = State::new(Settings::default());
    let row = install(&state).transfer.clone();
    assert_eq!((row.step(), row.share(), row.has_more_steps()), (None, None, false));
    row.begin_step(leg(StepKind::Download, 0, 1, false));
    assert_eq!((row.step(), row.share()), (Some(StepKind::Download), None), "its size is not known yet");
    assert_eq!(counted(&row, 2), [Some(50), Some(99)]);
    row.begin_step(leg(StepKind::Install, 0, 1, true));
    assert_eq!((row.step(), row.progress(), row.share()), (Some(StepKind::Install), (0, 0), None));
    assert!(!row.has_more_steps());
    assert_eq!(counted(&row, 4), [Some(25), Some(50), Some(75), Some(99)]);
    assert_eq!((row.progress(), row.moved()), ((100, 100), 200));
}

#[test]
fn steps_of_one_kind_share_a_share_that_only_grows() {
    let state = State::new(Settings::default());
    let row = install(&state).transfer.clone();
    let mut told = Vec::new();
    for at in 0..3 {
        row.begin_step(leg(StepKind::Unpack, at, 3, true));
        told.push(row.share());
        told.extend(counted(&row, 2));
    }
    assert_eq!(told, [None, Some(16), Some(33), Some(33), Some(50), Some(66), Some(66), Some(83), Some(99)]);
    assert!(told.is_sorted(), "{told:?}");
}

#[test]
fn no_time_is_left_while_a_person_decides_or_more_steps_follow() {
    let state = State::new(Settings::default());
    let row = install(&state).transfer.clone();
    row.begin_step(leg(StepKind::Download, 0, 1, false));
    half(&row);
    assert!(row.step_left().seconds.is_some() && row.whole_left().is_none(), "what follows has no known size");
    row.begin_step(leg(StepKind::Install, 0, 1, true));
    half(&row);
    assert!(row.step_left().seconds.is_some() && row.whole_left().is_some());
    row.set_asking(true);
    assert_eq!(row.step_left(), TimeLeft { seconds: None, is_stalled: false });
    assert_eq!(row.whole_left(), None);
}

#[test]
fn an_estimate_begun_anew_forgets_the_speed_before_it() {
    let state = State::new(Settings::default());
    let row = install(&state).transfer.clone();
    row.begin_step(leg(StepKind::Download, 0, 1, false));
    half(&row);
    assert!(row.step_left().seconds.is_some() && row.steady_rate().is_some());
    row.begin_step(leg(StepKind::Install, 0, 1, true));
    assert_eq!(row.steady_rate(), None);
    half(&row);
    assert!(row.step_left().seconds.is_some());
    row.set_asking(true);
    row.set_asking(false);
    assert_eq!(row.steady_rate(), None, "the time a person took is no speed");
}

#[test]
fn the_transfers_answer_tells_the_step_and_its_share() {
    let state = State::new(Settings::default());
    let row = install(&state).transfer.clone();
    let told = |row: &Transfer| row.step_json(Object::new()).end();
    assert_eq!(told(&row), r#"{"step":null,"share":null,"asking":false,"more_steps":false}"#);
    row.begin_step(leg(StepKind::Unpack, 0, 1, false));
    counted(&row, 4);
    assert_eq!(told(&row), r#"{"step":"unpack","share":99,"asking":false,"more_steps":true}"#);
}
