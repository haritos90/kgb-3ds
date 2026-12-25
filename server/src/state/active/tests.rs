use std::net::{IpAddr, Ipv4Addr};
use std::time::{Duration, Instant};

use super::*;
use crate::config::Settings;
use crate::state::{Finished, FinishedInstall, Phase, Versions};

const PEER: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));

/// Each finished job's kind and end.
fn rows(state: &State) -> Vec<(Kind, JobEnd)> {
    let row = |item: Finished| match item {
        Finished::Job(ended) => Some((ended.job.kind, ended.end)),
        Finished::Install(_) => None,
    };
    state.finished().into_iter().filter_map(row).collect()
}

/// Every kind but those whose rows the installer records.
fn job_kinds() -> Vec<Kind> {
    let all = [
        Kind::Upload,
        Kind::Replace,
        Kind::Download,
        Kind::Install,
        Kind::Queued,
        Kind::Hash,
        Kind::Copy,
        Kind::Move,
        Kind::Delete,
        Kind::Measure,
        Kind::Extract,
        Kind::Convert,
        Kind::CardTest,
        Kind::TitleScan,
        Kind::Check,
        Kind::Uninstall,
        Kind::Rename,
        Kind::NewFolder,
        Kind::Undo,
        Kind::Clear,
        Kind::Backup,
        Kind::Restore,
        Kind::Export,
    ];
    // A new kind stops this building until listed above.
    let is_installers = |kind: &Kind| match kind {
        Kind::Install | Kind::Queued => true,
        Kind::Upload
        | Kind::Replace
        | Kind::Download
        | Kind::Hash
        | Kind::Copy
        | Kind::Move
        | Kind::Delete
        | Kind::Measure
        | Kind::Extract
        | Kind::Convert
        | Kind::CardTest
        | Kind::TitleScan
        | Kind::Check
        | Kind::Uninstall
        | Kind::Rename
        | Kind::NewFolder
        | Kind::Undo
        | Kind::Clear
        | Kind::Backup
        | Kind::Restore
        | Kind::Export => false,
    };
    all.into_iter().filter(|kind| !is_installers(kind)).collect()
}

#[test]
fn every_job_shown_ends_as_one_row_however_its_code_lets_go() {
    let state = State::new(Settings::default());
    let kinds = job_kinds();
    for (at, kind) in kinds.iter().enumerate() {
        let active = state.begin_from(PEER, Job::new(*kind, Subject::Items(at)), 0, 0);
        match at % 3 {
            0 => drop(active),
            1 => active.transfer.cancel(),
            _ => active.end(JobEnd::Done),
        }
    }
    assert!(state.transfers().is_empty());
    let ended = |at: usize| match at % 3 {
        0 => JobEnd::Failed(Failure::Failed.into()),
        1 => JobEnd::Cancelled,
        _ => JobEnd::Done,
    };
    let wanted: Vec<(Kind, JobEnd)> = kinds.iter().enumerate().map(|(at, kind)| (*kind, ended(at))).collect();
    assert_eq!(rows(&state), wanted);
}

#[test]
fn an_install_keeps_its_row_through_a_later_uninstall_of_its_name() {
    let state = State::new(Settings::default());
    state.begin_install(Some(PEER), "Lantern Bay.cia", 1, Versions::default()).hand_over();
    state.finish_install(FinishedInstall::new("Lantern Bay.cia", 1, Duration::ZERO, None));
    state.begin(Job::new(Kind::Uninstall, Subject::Title("Lantern Bay".into())), 0, Reach::Anywhere).end(JobEnd::Done);
    assert_eq!(state.finished().len(), 2);
    assert!(state.finished_installs().iter().all(|install| install.name == "Lantern Bay.cia"));
}

#[test]
fn a_paused_upload_stays_listed_until_resumed_cancelled_or_too_late() {
    let state = State::new(Settings::default());
    let job = Job::new(Kind::Upload, Subject::Path("/big.bin".into()));
    let first = state.begin_from(PEER, job.clone(), 10, 0);
    let id = first.transfer.id();
    first.transfer.add(6);
    first.close::<()>(&Err(Failure::Paused.into()));
    let listed = state.transfers();
    assert!(listed.len() == 1 && listed[0].phase() == Phase::Waiting && !state.is_writing());
    assert!(rows(&state).is_empty() && state.resume_held(&job, None, IpAddr::V4(Ipv4Addr::LOCALHOST), 10, 4).is_none());
    let resumed = state.resume_held(&job, None, PEER, 10, 4).expect("held for its sender");
    assert_eq!((resumed.transfer.id(), resumed.transfer.done()), (id, 4));
    resumed.transfer.add(6);
    resumed.close(&Ok(()));
    assert_eq!(rows(&state), [(Kind::Upload, JobEnd::Done)]);
    assert!(state.transfers().is_empty());
    // One never resumed ends as broken; one cancelled, as cancelled.
    state.begin_from(PEER, job.clone(), 10, 0).hold();
    state.end_stale_held(Instant::now() + HELD_UPLOAD_GRACE);
    let late = state.begin_from(PEER, job, 10, 0);
    let late_id = late.transfer.id();
    late.hold();
    assert!(state.cancel(late_id) && state.transfers().is_empty());
    let ends: Vec<JobEnd> = rows(&state).into_iter().skip(1).map(|row| row.1).collect();
    assert_eq!(ends, [JobEnd::Failed(Failure::UploadInterrupted.into()), JobEnd::Cancelled]);
}

#[test]
fn what_stays_out_of_the_list_never_shows_or_leaves_a_row() {
    let state = State::new(Settings::default());
    let job = Job::new(Kind::Download, Subject::Path("/clip.mp4".into()));
    let quiet = state.begin_unlisted(PEER, job.clone(), 4, 0);
    assert!(state.transfers().is_empty());
    quiet.close::<()>(&Err(Failure::Paused.into()));
    drop(state.begin_unlisted(PEER, job, 4, 0));
    assert!(state.transfers().is_empty() && rows(&state).is_empty());
}

#[test]
fn holds_checks_expire_stale_entries() {
    let state = State::new(Settings::default());
    let job = Job::new(Kind::Upload, Subject::Path("/d/stale.bin".into()));
    state.begin_from(PEER, job, 12, 0).hold();
    if let Some(held) = state.held.locked().first_mut() {
        held.since = Instant::now().checked_sub(HELD_UPLOAD_GRACE).unwrap();
    }
    assert!(!state.holds("/d/stale.bin"));
    assert!(!state.holds_same("/d/STALE.BIN"));
}

#[test]
fn an_announced_row_shows_at_once_and_its_queued_work_takes_it() {
    let state = Arc::new(State::new(Settings::default()));
    let listed = || state.transfers().iter().map(|row| row.id()).collect::<Vec<_>>();
    let first = state.announce("Sample");
    let twin = state.announce("Sample");
    let row = state.transfers()[0].clone();
    assert_eq!((row.job().kind, row.phase(), listed().len()), (Kind::Queued, Phase::Waiting, 2));
    // What its person cancelled meanwhile stays cancelled.
    row.cancel();
    let queued = state.begin_announced("Sample");
    assert_eq!((queued.transfer.id(), listed().len()), (row.id(), 2), "no second row");
    assert!(queued.transfer.is_cancelled());
    drop(first);
    assert_eq!(listed().len(), 2, "its work holds it now");
    drop(twin);
    assert_eq!(listed(), [row.id()], "work never queued leaves nothing");
    drop(queued);
    assert!(listed().is_empty() && rows(&state).is_empty());
    let unannounced = state.begin_announced("Other");
    assert_eq!((listed(), unannounced.transfer.phase()), (vec![unannounced.transfer.id()], Phase::Waiting));
}
