//! Downloads joined into one row per reading; installs' words.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use super::*;
use crate::config::Settings;
use crate::failure::Failure;
use crate::state::{Reach, Subject};

const PHONE: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));
const LAPTOP: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 21));

/// `bytes` of `path` sent to `peer`, then ended by `end`.
fn read(state: &Arc<State>, peer: IpAddr, path: &str, bytes: u64, end: JobEnd) {
    let active = state.begin_from(peer, Job::new(Kind::Download, Subject::Path(path.into())), bytes, 0);
    active.transfer.add_done(bytes);
    active.end(end);
}

/// Each row's path, device, bytes and end.
fn rows(state: &State) -> Vec<(String, Option<IpAddr>, u64, JobEnd)> {
    let row = |item: Finished| match item {
        Finished::Job(ended) => Some((ended.job.path()?.to_string(), ended.peer, ended.done, ended.end)),
        Finished::Install(_) => None,
    };
    state.finished().into_iter().filter_map(row).collect()
}

#[test]
fn ranges_of_one_file_to_one_device_make_one_row() {
    let state = State::new(Settings::default());
    let broken = JobEnd::Failed(Failure::ConnectionClosed.into());
    read(&state, PHONE, "/a.mp4", 100, JobEnd::Done);
    read(&state, PHONE, "/a.mp4", 50, broken.clone());
    assert_eq!(rows(&state), [("/a.mp4".into(), Some(PHONE), 150, broken)]);
    // Another device, then another file, each start a row.
    read(&state, LAPTOP, "/a.mp4", 10, JobEnd::Done);
    read(&state, PHONE, "/b.png", 20, JobEnd::Done);
    // The first row is no longer the newest download.
    read(&state, PHONE, "/a.mp4", 5, JobEnd::Done);
    let sent: Vec<(Option<IpAddr>, u64)> = rows(&state).into_iter().map(|row| (row.1, row.2)).collect();
    assert_eq!(sent, [(Some(PHONE), 150), (Some(LAPTOP), 10), (Some(PHONE), 20), (Some(PHONE), 5)]);
}

#[test]
fn a_reading_moves_up_past_other_work_and_adds_its_time() {
    let state = State::new(Settings::default());
    read(&state, PHONE, "/a.mp4", 100, JobEnd::Done);
    state.begin(Job::new(Kind::Delete, Subject::Path("/c.txt".into())), 0, Reach::Anywhere).end(JobEnd::Done);
    read(&state, PHONE, "/a.mp4", 100, JobEnd::Done);
    let kinds: Vec<Kind> = state
        .finished()
        .into_iter()
        .filter_map(|item| if let Finished::Job(ended) = item { Some(ended.job.kind) } else { None })
        .collect();
    assert_eq!(kinds, [Kind::Delete, Kind::Download]);
    assert_eq!(rows(&state)[1].2, 200);
}

#[test]
fn an_install_reads_as_its_title_what_it_did_and_versions() {
    let at = |from: Option<&str>, to: &str| Versions {
        from: from.and_then(Version::parse),
        to: Version::parse(to),
        ..Versions::default()
    };
    let mut install = FinishedInstall::new("/cias/Pocket Garden.cia", 1, Duration::ZERO, None);
    install.versions = at(Some("1.0.0"), "1.2.0");
    let words = |install: &FinishedInstall| (install.text(Language::DEFAULT), install.versions.text(Language::DEFAULT));
    assert_eq!(words(&install), ("Installed update Pocket Garden".into(), "1.0.0 → 1.2.0".into()));
    install.versions = at(None, "1.0.0");
    assert_eq!(words(&install), ("Installed Pocket Garden".into(), "1.0.0".into()));
    install.failure = Some(Failure::SdFull.into());
    assert_eq!(install.text(Language::DEFAULT), "Pocket Garden", "a failed one names only its title");
}

#[test]
fn finished_work_records_its_completion_time() {
    let before = time::now();
    let state = State::new(Settings::default());
    read(&state, PHONE, "/a.mp4", 100, JobEnd::Done);
    let install = FinishedInstall::new("a.cia", 1, Duration::ZERO, None);
    state.finish_install(install);
    let after = time::now();
    for item in state.finished() {
        let at = item.ended_at().expect("a completion time");
        assert!((before..=after).contains(&at), "{at} outside {before}..={after}");
    }
}

#[test]
fn a_joined_download_keeps_the_later_completion_time() {
    let state = State::new(Settings::default());
    let first = FinishedJob {
        job: Job::new(Kind::Download, Subject::Path("/a.mp4".into())),
        done: 100,
        total: 100,
        counts_items: false,
        found: 0,
        skipped: 0,
        end: JobEnd::Done,
        took: Duration::from_secs(1),
        undo: None,
        peer: Some(PHONE),
        ended_at: Some(1_795_700_000),
        seq: 0,
        moved: Vec::new(),
        deleted: Vec::new(),
    };
    let later = FinishedJob { done: 50, total: 50, ended_at: Some(1_795_700_120), ..first.clone() };
    state.finish_job(first);
    state.finish_job(later);
    assert_eq!(state.finished()[0].ended_at(), Some(1_795_700_120));
}

#[test]
fn ring_tracks_evicted_seq_only_when_capacity_drops_jobs() {
    let state = State::new(Settings::default());
    // Repeating scans and merged downloads never advance evicted_seq.
    for _ in 0..5 {
        state.begin(Kind::TitleScan.into(), 0, Reach::Anywhere).end(JobEnd::Done);
    }
    read(&state, PHONE, "/a.mp4", 10, JobEnd::Done);
    read(&state, PHONE, "/a.mp4", 20, JobEnd::Done);
    assert_eq!(state.finished_since(None).unwrap().evicted_seq, 0);

    // Filling to exact capacity keeps evicted_seq at zero.
    let fill = FINISHED_KEPT - state.finished().len();
    for i in 0..fill {
        state.begin(Job::new(Kind::Upload, Subject::Path(format!("/f{i}.bin"))), 0, Reach::Anywhere).end(JobEnd::Done);
    }
    let full = state.finished_since(None).unwrap();
    assert_eq!(full.items.len(), FINISHED_KEPT);
    assert_eq!(full.evicted_seq, 0);

    // Next job evicts the oldest entry and advances evicted_seq.
    let oldest_seq = match &full.items[0].row {
        Finished::Job(ended) => ended.seq,
        Finished::Install(_) => panic!("expected job"),
    };
    state.begin(Job::new(Kind::Upload, Subject::Path("/overflow.bin".into())), 0, Reach::Anywhere).end(JobEnd::Done);
    let after = state.finished_since(Some(full.stamp)).unwrap();
    assert_eq!(after.evicted_seq, oldest_seq);

    // An install evicting a job also advances evicted_seq.
    let next_oldest = match &after.items[0].row {
        Finished::Job(ended) => ended.seq,
        Finished::Install(_) => panic!("expected job"),
    };
    state.finish_install(FinishedInstall::new("a.cia", 1, Duration::ZERO, None));
    let after_install = state.finished_since(Some(after.stamp)).unwrap();
    assert_eq!(after_install.evicted_seq, next_oldest);
}
