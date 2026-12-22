use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::config::Settings;
use crate::failure::Failure;
use crate::state::{FinishedInstall, Job, JobEnd, Reach, Subject, Versions, Weight};

fn begin(state: &Arc<State>, kind: Kind) -> crate::state::Active {
    state.begin(Job::new(kind, Subject::Name("a.cia".into())), 1, Reach::Anywhere)
}

/// Every way a job can end.
fn endings() -> [JobEnd; 7] {
    let fault = || Failure::ConnectionClosed.into();
    [
        JobEnd::Done,
        JobEnd::Cancelled,
        JobEnd::Dropped(fault()),
        JobEnd::Failed(fault()),
        JobEnd::Newer("1.2.3".into()),
        JobEnd::Ready,
        JobEnd::Warned(fault()),
    ]
}

#[test]
fn only_major_jobs_count_as_running_work() {
    for kind in Kind::ALL {
        let state = State::new(Settings::default());
        let active = begin(&state, kind);
        assert_eq!(state.work_count(), usize::from(kind.weight() == Weight::Major), "{kind:?}");
        active.end(JobEnd::Done);
        assert_eq!(state.work_count(), 0, "{kind:?}");
    }
}

#[test]
fn a_minor_job_beside_a_major_one_adds_nothing() {
    let state = State::new(Settings::default());
    assert_eq!(state.work_count(), 0);
    let download = begin(&state, Kind::Download);
    let scan = begin(&state, Kind::TitleScan);
    let check = begin(&state, Kind::Check);
    let queued = begin(&state, Kind::Queued);
    assert_eq!(state.work_count(), 0);
    let upload = begin(&state, Kind::Upload);
    assert_eq!(state.work_count(), 1);
    for active in [download, scan, check, queued, upload] {
        active.end(JobEnd::Done);
    }
    assert_eq!(state.work_count(), 0);
}

#[test]
fn every_kind_counts_each_ending_by_its_weight() {
    for kind in Kind::ALL {
        for end in endings() {
            let state = State::new(Settings::default());
            let expected = match (&end, kind.weight()) {
                (_, Weight::Minor) | (JobEnd::Cancelled | JobEnd::Dropped(_) | JobEnd::Warned(_), _) => {
                    Ended::default()
                }
                (JobEnd::Failed(_), Weight::Major) => Ended { ok: 0, failed: 1 },
                (JobEnd::Done | JobEnd::Newer(_) | JobEnd::Ready, Weight::Major) => Ended { ok: 1, failed: 0 },
            };
            begin(&state, kind).end(end.clone());
            assert_eq!(state.work_ended(), expected, "{kind:?} ending {end:?}");
        }
    }
}

#[test]
fn ends_are_counted_by_how_they_went() {
    let state = State::new(Settings::default());
    begin(&state, Kind::Upload).end(JobEnd::Done);
    begin(&state, Kind::Copy).end(JobEnd::Done);
    begin(&state, Kind::Delete).end(JobEnd::Failed(Failure::ConnectionClosed.into()));
    begin(&state, Kind::Move).end(JobEnd::Cancelled);
    assert_eq!(state.work_ended(), Ended { ok: 2, failed: 1 });
}

#[test]
fn a_failed_update_check_counts_for_nothing_and_so_do_minor_jobs() {
    let state = State::new(Settings::default());
    begin(&state, Kind::TitleScan).end(JobEnd::Done);
    begin(&state, Kind::Check).end(JobEnd::Failed(Failure::ConnectionClosed.into()));
    begin(&state, Kind::Check).end(JobEnd::Newer("1.2.3".into()));
    begin(&state, Kind::Download).end(JobEnd::Failed(Failure::ConnectionClosed.into()));
    begin(&state, Kind::Rename).end(JobEnd::Done);
    assert_eq!(state.work_ended(), Ended::default());
}

#[test]
fn installs_count_by_how_they_ended() {
    let state = State::new(Settings::default());
    state.finish_install(FinishedInstall::new("a.cia", 1, Duration::ZERO, None));
    state.finish_install(FinishedInstall::new("b.cia", 1, Duration::ZERO, Some(Failure::ConnectionClosed.into())));
    state.finish_install(FinishedInstall::new("c.cia", 1, Duration::ZERO, Some(Failure::Cancelled.into())));
    assert_eq!(state.work_ended(), Ended { ok: 1, failed: 1 });
}

#[test]
fn an_install_sent_by_a_device_is_work_as_one_from_the_console_is() {
    let state = State::new(Settings::default());
    let device = Some("192.168.1.20".parse().unwrap());
    let sent = state.begin_install(device, "a.cia", 1, Versions::default());
    assert_eq!(state.work_count(), 1);
    // The installer records the ending, then drops the listing.
    state.finish_install(FinishedInstall::new("a.cia", 1, Duration::ZERO, None));
    drop(sent);
    assert_eq!((state.work_count(), state.work_ended()), (0, Ended { ok: 1, failed: 0 }));
}

#[test]
fn what_ended_after_a_reading_is_the_difference() {
    let state = State::new(Settings::default());
    begin(&state, Kind::Upload).end(JobEnd::Done);
    let base = state.work_ended();
    assert_eq!(base.since(base), Ended::default());
    begin(&state, Kind::Upload).end(JobEnd::Done);
    begin(&state, Kind::Upload).end(JobEnd::Failed(Failure::ConnectionClosed.into()));
    assert_eq!(state.work_ended().since(base), Ended { ok: 1, failed: 1 });
}
