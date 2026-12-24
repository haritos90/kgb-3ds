//! The write rule, a restart and a damaged file.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use lang::Language;

use super::*;
use crate::config::Settings;
use crate::platform::{Entry, FileRead, FileWrite, Space};
use crate::state::{Outcome, Reach, UpdateNote};

/// A card that counts the files made on it.
struct Counting {
    inner: HostFs,
    created: AtomicUsize,
}

impl Counting {
    fn on(name: &str) -> Counting {
        Counting { inner: card(name), created: AtomicUsize::new(0) }
    }

    fn writes(&self) -> usize {
        self.created.load(Ordering::Relaxed)
    }
}

impl Fs for Counting {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.created.fetch_add(1, Ordering::Relaxed);
        self.inner.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

/// Ends a job with a row.
fn end_one(state: &Arc<State>, at: usize) {
    state.begin_from(PHONE, Job::new(Kind::Upload, Subject::Path(format!("/file-{at}.bin"))), 10, 0).end(JobEnd::Done);
}

#[test]
fn a_batch_of_two_hundred_files_writes_the_list_once_after_its_last() {
    let (state, fs) = (State::new(Settings::default()), Counting::on("burst"));
    let mut now = Instant::now();
    let poll = |state: &Arc<State>, now: Instant| {
        if state.is_finished_due(now) {
            state.save_finished(&fs, false).unwrap();
        }
    };
    for at in 0..200 {
        end_one(&state, at);
        now += Duration::from_millis(40);
        poll(&state, now);
    }
    assert_eq!(fs.writes(), 0, "no write while files keep coming");
    // Still, but a job is listed.
    let running = state.begin(Job::new(Kind::Download, Subject::Path("/big.iso".into())), 1 << 30, Reach::Anywhere);
    for _ in 0..(DONE_LIST_STILL.as_secs() * 4) {
        now += Duration::from_millis(250);
        poll(&state, now);
    }
    assert_eq!(fs.writes(), 0, "no write while a job runs");
    running.end(JobEnd::Done);
    for _ in 0..(DONE_LIST_STILL.as_secs() * 4 - 1) {
        now += Duration::from_millis(250);
        poll(&state, now);
    }
    assert_eq!(fs.writes(), 0, "not before the list has been still");
    for _ in 0..240 {
        now += Duration::from_millis(250);
        poll(&state, now);
    }
    assert_eq!(fs.writes(), 1, "one write for 201 rows, then none while nothing changes");
    let kept = decode(&card::read_capped(&fs, DONE_FILE, FILE_BYTES_MAX).unwrap()).unwrap();
    assert_eq!(kept.len(), FINISHED_KEPT);
    assert_eq!(kept, after_a_restart(&state.finished()));
}

#[test]
fn a_list_that_did_not_change_is_not_written_again_even_when_closing() {
    let (state, fs) = (State::new(Settings::default()), Counting::on("closing"));
    end_one(&state, 0);
    assert!(state.save_finished(&fs, true).unwrap());
    assert!(!state.save_finished(&fs, true).unwrap() && !state.save_finished(&fs, false).unwrap());
    assert_eq!(fs.writes(), 1);
    end_one(&state, 1);
    assert!(state.save_finished(&fs, true).unwrap());
    assert_eq!(fs.writes(), 2);
}

#[test]
fn a_failed_write_is_tried_again_when_the_list_changes_or_the_app_closes() {
    let (state, fs) = (State::new(Settings::default()), card("failing"));
    end_one(&state, 0);
    // A folder in the part's place stops the write.
    fs.mkdir(&card::part_path(DONE_FILE)).unwrap();
    let mut now = Instant::now();
    assert!(!state.is_finished_due(now));
    now += DONE_LIST_STILL;
    assert!(state.is_finished_due(now));
    assert!(state.save_finished(&fs, false).is_err());
    now += DONE_LIST_STILL * 10;
    assert!(!state.is_finished_due(now), "no loop of tries over one list");
    fs.remove_dir(&card::part_path(DONE_FILE)).unwrap();
    assert!(state.save_finished(&fs, true).unwrap(), "closing tries once more");
}

#[test]
fn a_new_run_lists_the_rows_of_the_last_one_before_its_own() {
    let (before, fs) = (State::new(Settings::default()), card("restart"));
    for row in every_row().into_iter().take(FINISHED_KEPT - 2) {
        match row {
            Finished::Install(install) => before.finish_install(install),
            Finished::Job(ended) => before.finish_job(ended),
        }
    }
    before.finish_install(install("Stale.cia", None, Some(Failure::ListStale.into())));
    before.finish_install(install("Fresh.cia", None, None));
    assert!(before.save_finished(&fs, true).unwrap());
    let after = State::new(Settings::default());
    end_one(&after, 1);
    after.restore_finished(&fs, false);
    let (was, now) = (before.finished(), after.finished());
    assert_eq!(now.len(), FINISHED_KEPT, "the newest of both, no more");
    // Equal as each row reads: its texts, outcome and times.
    let mine = now.last().unwrap();
    assert!(matches!(mine, Finished::Job(ended) if ended.job.path() == Some("/file-1.bin")));
    let restored = &now[..now.len() - 1];
    assert_eq!(restored, &after_a_restart(&was)[was.len() - restored.len()..]);
    let texts = |rows: &[Finished]| {
        rows.iter()
            .filter_map(|row| {
                row.as_install().map(|i| (i.text(Language::DEFAULT), i.versions.text(Language::DEFAULT), i.outcome()))
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(texts(restored), texts(&was[was.len() - restored.len()..]));
    assert_eq!((after.installs_ok(), after.installs_failed()), (0, 0), "the counters are of this run");
    assert!(!after.is_finished_due(Instant::now() + DONE_LIST_STILL * 2), "what was just read is not written again");
}

#[test]
fn a_job_cut_off_as_the_app_closes_reads_as_interrupted_after_it() {
    let (state, fs) = (State::new(Settings::default()), card("cut-off"));
    end_one(&state, 0);
    let running = state.begin_from(PHONE, Job::new(Kind::Upload, Subject::Path("/video.mp4".into())), 100, 0);
    running.transfer.add_done(40);
    let installing = state.begin_install(Some(PHONE), "Lantern Bay.cia", 50, Versions::default());
    let waiting = state.begin_queued("Checkpoint.cia", 7);
    assert!(state.save_finished(&fs, true).unwrap());
    assert_eq!(state.finished().len(), 1, "this run's own list is left as it was");
    let after = State::new(Settings::default());
    after.restore_finished(&fs, false);
    let rows = after.finished();
    assert_eq!(rows.len(), 4);
    let ended = |row: &Finished| match row {
        Finished::Job(ended) => (ended.job.path().unwrap_or_default().to_string(), ended.end.clone(), ended.outcome()),
        Finished::Install(i) => (i.name.clone(), JobEnd::Failed(i.failure.clone().unwrap()), i.outcome()),
    };
    let interrupted = JobEnd::Failed(Failure::Interrupted.into());
    let cut: Vec<_> = rows[1..].iter().map(ended).collect();
    assert_eq!(cut[0], ("/video.mp4".into(), interrupted.clone(), Outcome::Failure));
    assert_eq!(cut[1], ("Lantern Bay.cia".into(), interrupted.clone(), Outcome::Failure));
    assert_eq!(cut[2], ("Checkpoint.cia".into(), interrupted, Outcome::Failure));
    let Finished::Job(video) = &rows[1] else { panic!("a job") };
    assert_eq!((video.done, video.total, video.peer), (40, 100, Some(PHONE)));
    drop((running, installing, waiting));
}

#[test]
fn a_cut_or_damaged_file_starts_the_list_empty_and_says_so_once() {
    let fs = card("damaged");
    let lines = |state: &State| state.with_log_since(0, |fresh| fresh.lines.count());
    let state = State::new(Settings::default());
    state.restore_finished(&fs, false);
    assert_eq!((state.finished().len(), lines(&state)), (0, 0), "a first start says nothing");
    let whole = encode(&every_row()[..FINISHED_KEPT]);
    let cases: [&[u8]; 4] = [&whole.as_bytes()[..whole.len() / 2], b"", b"\xff\xfe not text", &[b'x'; 300]];
    for bytes in cases {
        put(&fs, DONE_FILE, bytes);
        let state = State::new(Settings::default());
        end_one(&state, 0);
        state.restore_finished(&fs, false);
        assert_eq!((state.finished().len(), lines(&state)), (1, 1), "this run's own row stays");
    }
    let too_large = vec![b' '; FILE_BYTES_MAX as usize + 1];
    put(&fs, DONE_FILE, &too_large);
    let state = State::new(Settings::default());
    state.restore_finished(&fs, false);
    assert_eq!((state.finished().len(), lines(&state)), (0, 1));
}

#[test]
fn what_a_row_said_of_the_world_is_said_again_for_the_new_run() {
    let fs = card("settled");
    let (state, ahead) = (State::new(Settings::default()), "99.0.0");
    let row = |end| Finished::Job(job(Kind::Check, Subject::Check(Check::App), end));
    let download = |end| Finished::Job(job(Kind::Download, Subject::Title(format!("{} 0.0.1", crate::NAME)), end));
    let rows = [row(JobEnd::Newer("0.0.1".into())), row(JobEnd::Newer(ahead.into())), download(JobEnd::Ready)];
    put(&fs, DONE_FILE, encode(&rows).as_bytes());
    let ends = |state: &State| -> Vec<JobEnd> {
        state
            .finished()
            .into_iter()
            .filter_map(|row| if let Finished::Job(ended) = row { Some(ended.end) } else { None })
            .collect()
    };
    state.restore_finished(&fs, false);
    assert_eq!(ends(&state), [JobEnd::Done, JobEnd::Newer(ahead.into()), JobEnd::Done]);
    let waiting = State::new(Settings::default());
    waiting.restore_finished(&fs, true);
    assert_eq!(ends(&waiting)[2], JobEnd::Ready);
}

#[test]
fn an_update_lists_once_though_both_runs_listed_it() {
    let fs = card("update");
    let before = State::new(Settings::default());
    let mut sent = install("kgb-new.cia", None, None);
    sent.versions = Versions { from: Version::parse("0.1.0"), to: Version::parse(VERSION), ..Versions::default() };
    sent.peer = Some(PHONE);
    before.finish_install(install("Other.cia", None, None));
    before.finish_install(sent.clone());
    before.save_finished(&fs, true).unwrap();
    let after = State::new(Settings::default());
    after.restore_finished(&fs, false);
    let note = UpdateNote::leaving("activity", Some(&sent));
    after.resume_update(&note);
    let rows = after.finished_installs();
    let is_update = |install: &&FinishedInstall| install.versions.to == Version::parse(VERSION);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows.iter().filter(is_update).count(), 1);
    assert_eq!(rows.iter().filter(is_update).map(|install| install.name.as_str()).collect::<Vec<_>>(), [crate::NAME]);
    assert_eq!(rows.iter().find(is_update).and_then(|install| install.ended_at), sent.ended_at);
}

#[test]
fn the_undo_entries_the_rows_offer_are_those_of_jobs() {
    let state = State::new(Settings::default());
    state.finish_job(FinishedJob { undo: Some(4), ..job(Kind::Delete, Subject::Items(2), JobEnd::Done) });
    state.finish_job(FinishedJob { undo: None, ..job(Kind::Copy, Subject::Items(2), JobEnd::Done) });
    state.finish_install(install("a.cia", None, None));
    assert_eq!(state.finished_undos(), [4]);
    state.forget_undo(&[4]);
    assert!(state.finished_undos().is_empty());
}

#[test]
fn rows_read_back_alike_get_numbers_of_their_own() {
    let sd = card("done-numbers");
    let before = State::new(Settings::default());
    let made = || FinishedJob::done(Job::new(Kind::NewFolder, Subject::Path("/roms".into())));
    (0..3).for_each(|_| before.finish_job(made()));
    assert!(before.save_finished(&sd, false).unwrap());
    let after = State::new(Settings::default());
    after.finish_job(made());
    after.restore_finished(&sd, false);
    let mut numbers: Vec<u32> = after.finished_since(None).unwrap().items.iter().map(|item| item.number).collect();
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), 4);
}
