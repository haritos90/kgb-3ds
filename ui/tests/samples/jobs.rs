//! The jobs of the first tab: each kind, each state.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Counts, Flowing, HomeControls, JobDetail, JobLine, JobList, JobMotion, JobRow, Kind, Line,
    Stage, Tab, Tone, WhenDone,
};
use ui::screens::{JOBS_WINDOW, clock, job_words, jobs_in_view};

use super::{GB, MB, capital, dates, fill, language, own, text};

/// Jobs by section, each as the list opens it.
#[derive(Clone, Default)]
pub(super) struct Jobs {
    pub active: Vec<JobDetail>,
    pub queued: Vec<JobDetail>,
    pub done: Vec<JobDetail>,
}

pub(super) const VILLA: &str = "Island Villa: New Day";
/// The speed of every running sample.
pub(super) const RATE: f64 = 1.9 * MB;
/// When most samples ended.
const ENDED: &str = "14:02";

/// A job's name from its kind's label.
pub(super) fn named(label: Label, subject: &str) -> String {
    fill(label, &[subject])
}

/// A count of files and folders, as a job's subject.
pub(super) fn items(count: u32) -> String {
    language().locale().counted(Label::CountItems, count as usize)
}

/// A row; a name with slashes is a path, split.
fn row(kind: Kind, name: &str, note: &str, tone: Tone) -> JobRow {
    let id = name.bytes().fold(kind as usize + 7, |sum, byte| sum.wrapping_mul(31) ^ usize::from(byte)) | 1 << 31;
    let (folder, name) = name.rfind('/').map_or(("", name), |at| (&name[..=at], &name[at + 1..]));
    let (folder, name, version, note) = (own(folder), own(name), String::new(), own(note));
    JobRow { id, kind, folder, name, version, note, tone, is_over: false, slide_x: 0 }
}

/// A job `part` of the way through `total` bytes.
pub(super) fn running(kind: Kind, name: &str, part: f64, total: f64) -> JobDetail {
    let left = (total * (1.0 - part) / RATE) as u64;
    JobDetail {
        row: row(kind, name, &fill(Label::PercentSmall, &[&format!("{:.0}", part * 100.0)]), Tone::Plain),
        words: Vec::new(),
        stage: Stage::Running,
        done: (total * part) as u64,
        total: total as u64,
        share: Some((part * 100.0) as u8),
        counts: Counts::Bytes,
        elapsed: (total * part / RATE) as u64,
        left: Some(left),
        found: 0,
        when: String::new(),
    }
}

/// A running job that counts something else than bytes.
pub(super) fn counting(kind: Kind, name: &str, (done, total): (u64, u64), elapsed: u64) -> JobDetail {
    let job = running(kind, name, done as f64 / total as f64, 1.0);
    if kind != Kind::Scan {
        return JobDetail { done, total, counts: Counts::Items, elapsed, left: None, ..job };
    }
    let marks = language().locale().marks;
    let note = fill(Label::PositionOf, &[&marks.count(done), &marks.count(total)]);
    let row = JobRow { note, ..job.row };
    JobDetail { row, done, total, share: None, counts: Counts::Titles, elapsed, left: None, ..job }
}

/// What an app's install does, `percent` through `step`.
pub(super) fn doing(step: Label, percent: u8) -> Line {
    let share = fill(Label::PercentSmall, &[&percent.to_string()]);
    Line::new(fill(Label::JobStepShare, &[&text(step), &share]), Tone::Plain)
}

/// Held by a question.
pub(super) fn asks() -> Line {
    Line::new(text(Label::JobNeedsAnswer), Tone::Warn)
}

/// A Store app's install `part` through `step`.
pub(super) fn stepping(step: Label, name: &str, part: f64, total: f64) -> JobDetail {
    let job = running(Kind::Install, name, part, total);
    let note = doing(step, (part * 100.0) as u8).text;
    JobDetail { row: JobRow { note, ..job.row }, ..job }
}

/// One held by a question, its download done.
fn asking(name: &str, total: f64) -> JobDetail {
    let job = noted(running(Kind::Install, name, 0.99, total), Label::JobNeedsAnswer, Tone::Warn);
    JobDetail { stage: Stage::Asking, done: job.total, left: None, ..job }
}

/// An install or upload whose turn has not come.
pub(super) fn waiting(name: &str, total: f64) -> JobDetail {
    let size = ui::screens::size(total as u64, language().locale());
    let note = if total > 0.0 { size } else { text(Label::JobWaiting) };
    JobDetail {
        row: row(Kind::Queued, name, &note, Tone::Muted),
        stage: Stage::Waiting,
        share: None,
        ..running(Kind::Queued, name, 0.0, total)
    }
}

/// A job over: how it ended, what its row says.
pub(super) fn ended(kind: Kind, name: &str, total: f64, (note, tone): (&str, Tone), words: &[Line]) -> JobDetail {
    JobDetail {
        row: JobRow { is_over: true, ..row(kind, name, note, tone) },
        words: job_words(words),
        stage: Stage::Over,
        share: None,
        elapsed: (total / RATE) as u64,
        left: None,
        when: own(ENDED),
        ..running(kind, name, 1.0, total)
    }
}

/// A job over as it should be.
pub(super) fn ok(kind: Kind, name: &str, total: f64) -> JobDetail {
    ended(kind, name, total, (&text(Label::JobOk), Tone::Good), &[])
}

/// A job that failed: its cause, then what to do.
pub(super) fn failed(kind: Kind, name: &str, total: f64, cause: &str, advice: &[Label]) -> JobDetail {
    let words = [Line::new(own(cause), Tone::Bad)].into_iter();
    let words: Vec<Line> = words.chain(advice.iter().map(|label| Line::new(capital(*label), Tone::Plain))).collect();
    ended(kind, name, total, (&text(Label::JobFailed), Tone::Bad), &words)
}

/// With a version kept whole after the name.
pub(super) fn versioned(detail: JobDetail, version: &str) -> JobDetail {
    JobDetail { row: JobRow { version: own(version), ..detail.row }, ..detail }
}

/// With `note` in `tone` where the percent stood.
fn noted(detail: JobDetail, note: Label, tone: Tone) -> JobDetail {
    JobDetail { row: JobRow { note: text(note), tone, ..detail.row }, ..detail }
}

/// Lines under headings, job `selected` open.
fn lines(jobs: &Jobs, selected: Option<usize>) -> Vec<JobLine> {
    let parts =
        [(Label::SectionActive, &jobs.active), (Label::SectionQueued, &jobs.queued), (Label::SectionDone, &jobs.done)];
    let mut at = 0;
    let mut lines = Vec::new();
    for (label, details) in parts.into_iter().filter(|(_, details)| !details.is_empty()) {
        lines.push(JobLine::Section { name: text(label), count: details.len() });
        for detail in details {
            let is_open = selected == Some(at);
            lines.push(if is_open {
                JobLine::Open(Box::new(detail.clone()))
            } else {
                JobLine::Job(detail.row.clone())
            });
            at += 1;
        }
    }
    lines
}

/// The list scrolled `offset` pixels, or to its end.
fn list(jobs: &Jobs, selected: Option<usize>, offset: i32) -> JobList {
    let lines = lines(jobs, selected);
    let heights: Vec<i32> = lines.iter().map(JobLine::height).collect();
    let height: i32 = heights.iter().sum();
    let offset = JOBS_WINDOW.clamp(offset, height as usize);
    let (range, shift) = jobs_in_view(&heights, offset);
    JobList {
        empty: text(Label::EmptyNoActivity),
        lines: lines[range].to_vec(),
        shift,
        offset,
        height,
        motion: JobMotion::default(),
    }
}

/// The tab over `jobs`, the list `offset` pixels down.
pub(super) fn scrolled(jobs: &Jobs, selected: Option<usize>, offset: i32) -> BottomScreen {
    let is_busy = !jobs.active.is_empty() || !jobs.queued.is_empty();
    let unfinished = || jobs.active.iter().chain(&jobs.queued);
    let is_known = unfinished().all(|job| job.counts == Counts::Bytes && job.total > 0);
    let left: u64 = unfinished().map(|job| (job.total - job.done) / RATE as u64).sum();
    let left = match (jobs.active.as_slice(), jobs.queued.as_slice()) {
        // A job alone tells its own time.
        ([only], []) => only.left,
        _ => is_known.then_some(left),
    };
    let left = left.map_or_else(|| own("--"), clock);
    let body = HomeControls {
        stops_server: true,
        is_online: true,
        is_serving: true,
        jobs: list(jobs, selected, offset),
        has_options: selected.is_some(),
        when_done: when_done(Label::WhenDoneNothing, false, is_busy),
        summary: if is_busy { fill(Label::JobsLeft, &[&left]) } else { text(Label::JobsNone) },
        picker: None,
    };
    let flow = if jobs.active.is_empty() { Flowing::serving() } else { Flowing::jobs(0) };
    BottomScreen { tab: Tab::Home, body: Bottom::Home(body), prompt: None, flow: Some(flow), held: None }
}

pub(super) fn tab(jobs: &Jobs, selected: Option<usize>) -> BottomScreen {
    scrolled(jobs, selected, 0)
}

/// The tab with `change` made to its controls.
pub(super) fn with(mut screen: BottomScreen, change: impl FnOnce(&mut HomeControls)) -> BottomScreen {
    if let Bottom::Home(controls) = &mut screen.body {
        change(controls);
    }
    screen
}

/// One job over, opened.
pub(super) fn lone(detail: JobDetail) -> BottomScreen {
    let jobs = match detail.stage {
        Stage::Over => Jobs { done: vec![detail], ..Jobs::default() },
        Stage::Running | Stage::Asking => Jobs { active: vec![detail], ..Jobs::default() },
        Stage::Waiting => Jobs { queued: vec![detail], ..Jobs::default() },
    };
    tab(&jobs, Some(0))
}

/// The When done control; dimmed while no job runs.
pub(super) fn when_done(value: Label, is_set: bool, is_enabled: bool) -> WhenDone {
    WhenDone { value: text(value), is_set, is_enabled }
}

/// Two jobs of an hour ago.
fn earlier() -> Vec<JobDetail> {
    vec![ok(Kind::Upload, "Quarry Hunters 4 Ultimate.cia", 2.7 * GB), ok(Kind::Scan, &text(Label::JobTitles), 42.0)]
}

pub(super) fn idle() -> BottomScreen {
    tab(&Jobs { done: earlier(), ..Jobs::default() }, None)
}

pub(super) fn install() -> JobDetail {
    versioned(running(Kind::Install, VILLA, 0.41, 1.8 * GB), "1.0.0")
}

pub(super) fn busy() -> Jobs {
    Jobs { active: vec![install()], queued: vec![waiting("Checkpoint.cia", 2.1 * MB)], done: earlier() }
}

/// An install the card had no room for.
fn no_room() -> JobDetail {
    failed(Kind::Install, "Pocket Garden", 0.6 * GB, &capital(Label::ErrorSdFull), &[Label::FixFreeSpace])
}

/// A failure among what ended before and after it.
fn after_failure() -> Jobs {
    let installed = versioned(ok(Kind::Install, "Checkpoint", 2.1 * MB), "3.8.0");
    Jobs { done: [installed, no_room()].into_iter().chain(earlier()).collect(), ..Jobs::default() }
}

/// Everything unlike a plain transfer, running or waiting.
fn odd_ones() -> Jobs {
    let stalled =
        noted(running(Kind::Download, "/DCIM/Harbor Trip.mp4", 0.41, 310.0 * MB), Label::JobStalled, Tone::Warn);
    let paused = JobDetail { stage: Stage::Waiting, ..running(Kind::Upload, "/3ds/Lantern Bay.3dsx", 0.4, 1.2 * MB) };
    let unfinished = noted(paused.clone(), Label::JobUnfinished, Tone::Warn);
    let unfinished = JobDetail {
        row: JobRow {
            kind: Kind::Download,
            ..row(Kind::Download, "Moss Garden.cia", &text(Label::JobUnfinished), Tone::Warn)
        },
        ..unfinished
    };
    Jobs {
        active: vec![stalled, counting(Kind::Delete, &items(3), (2, 3), 5)],
        queued: vec![noted(paused, Label::JobWaiting, Tone::Muted), waiting("/3ds/Themes", 0.0), unfinished],
        done: Vec::new(),
    }
}

/// Names longer than any row, a path and a version.
fn long_names() -> Jobs {
    let run = versioned(running(Kind::Downgrade, super::LONG_TITLE, 0.62, 1.8 * GB), "12.10.31 → 1.0.0");
    let path = ok(Kind::Download, "/DCIM/Trips/2026/Coast Weekend/Harbor Trip Second Morning.mp4", 310.0 * MB);
    let cause = "Server answered 503 to the request for this file, and to each of the four that followed it";
    let failure = failed(Kind::NewFolder, super::LONG_FILE, 560.0 * MB, cause, &[Label::FixTryAgain]);
    Jobs { active: vec![run], queued: vec![waiting(super::LONG_FILE, 999.9 * MB)], done: vec![path, failure] }
}

/// The widest figures a job can have.
fn widest() -> JobDetail {
    JobDetail {
        done: (999.8 * MB) as u64,
        total: (999.9 * GB) as u64,
        elapsed: 35_999,
        left: Some(35_999),
        ..install()
    }
}

/// One job of every kind, over.
fn every_kind() -> Jobs {
    let job = |(i, kind): (usize, &Kind)| ok(*kind, &format!("Sample {}", i + 1), (i + 1) as f64 * 3.1 * MB);
    let kinds = Kind::ALL.iter().filter(|kind| **kind != Kind::Queued);
    Jobs { done: kinds.enumerate().map(job).collect(), ..Jobs::default() }
}

/// Titles installed, moved between versions and removed.
fn installs() -> Jobs {
    let over = |kind: Kind, name: &str, size: f64, version: &str| versioned(ok(kind, name, size * MB), version);
    let done = vec![
        over(Kind::Update, "Harbor San Luca", 41.2, "8.0.1 → 12.0.0"),
        over(Kind::Update, "Crystal Harbor 3D: Deep Water", 312.0, "1.0.0 → 1.2.0"),
        over(Kind::Install, super::LONG_TITLE, 1843.0, "1.0.0"),
        over(Kind::Downgrade, "Pocket Garden: Four Seasons Edition", 640.0, "2.1.0 → 1.0.0"),
        over(Kind::Uninstall, "Quarry Hunters 4 Ultimate: Deep Mines", 2765.0, ""),
    ];
    Jobs { done, ..Jobs::default() }
}

/// An install that ended with a warning.
fn warned() -> JobDetail {
    let words =
        [Line::new(capital(Label::ErrorListStale), Tone::Warn), Line::new(capital(Label::FixRefresh), Tone::Plain)];
    let note = text(Label::JobWarning);
    ended(Kind::Install, "Checkpoint", 2.1 * MB, (&note, Tone::Warn), &words)
}

/// A downgrade that broke off after deleting the newer version.
fn lost() -> JobDetail {
    let broken = failed(
        Kind::Downgrade,
        "Pocket Garden",
        96.0 * MB,
        &capital(Label::ErrorConnectionClosed),
        &[Label::FixTryAgain],
    );
    let mut words = broken.words.clone();
    words.push(Line::new(text(Label::JobOldGone), Tone::Warn));
    words.push(Line::new(text(Label::JobSaveBackupKept), Tone::Muted));
    JobDetail { words, ..broken }
}

/// A delete that can be taken back.
fn undoable() -> JobDetail {
    let note = text(Label::JobOk);
    let job = ended(Kind::Delete, "/3ds/Themes", 41.2 * MB, (&note, Tone::Good), &[]);
    JobDetail { when: dates::with(&format!("{{2026-11-24}}, {ENDED}")), elapsed: 2, ..job }
}

/// A Store app at `job`; the time left stays unknown.
fn stepped(job: JobDetail, selected: usize) -> BottomScreen {
    let jobs = Jobs { active: vec![versioned(job, "3.8.0")], ..busy() };
    with(tab(&jobs, Some(selected)), |tab| tab.summary = fill(Label::JobsLeft, &["--"]))
}

/// Every way a job ends, one of each.
fn every_end() -> Jobs {
    let word = |label: Label| text(label);
    let end = |kind, name: &str, label, tone| ended(kind, name, 40.0 * MB, (&word(label), tone), &[]);
    let news =
        |label: Label, kind, value: &[&str]| versioned(ok(kind, &text(Label::JobCheckApp), 2.0), &fill(label, value));
    let done = vec![
        versioned(ok(Kind::Install, "Checkpoint", 2.1 * MB), "3.8.0"),
        ok(Kind::Upload, "/movies/Harbor Trip.mkv", 2.7 * GB),
        end(Kind::Install, "Crystal Harbor 3D", Label::JobWarning, Tone::Warn),
        end(Kind::Download, "/DCIM/Harbor Trip.mp4", Label::JobFailed, Tone::Bad),
        end(Kind::Move, &items(5), Label::JobCancelled, Tone::Muted),
        news(Label::JobAvailable, Kind::Check, &["1.4.0"]),
    ];
    Jobs { done, ..Jobs::default() }
}

/// Mid-transition burst: Active drawer sliding down, Done row entering.
fn sliding() -> BottomScreen {
    let entering = ok(Kind::Upload, "Checkpoint.cia", 2.1 * MB);
    let done = [entering].into_iter().chain(earlier()).collect();
    let jobs = Jobs { active: vec![install()], queued: Vec::new(), done };
    let mut screen = tab(&jobs, Some(0));
    if let Bottom::Home(controls) = &mut screen.body {
        let upper_full: i32 = controls.jobs.lines[..2].iter().map(JobLine::height).sum();
        if let Some(JobLine::Job(row)) = controls.jobs.lines.get_mut(3) {
            row.slide_x = -48;
        }
        controls.jobs.motion = JobMotion {
            upper_lines: 2,
            upper_shown: upper_full - 18,
            upper_full,
            done_push: -10,
            upper_slides_from_top: true,
            is_exiting: false,
        };
    }
    screen
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let scan = JobDetail { found: 13, ..counting(Kind::Scan, &text(Label::JobTitles), (412, 1240), 8) };
    let cancelled = ended(Kind::Move, &items(5), 40.0 * MB, (&text(Label::JobCancelled), Tone::Muted), &[]);
    let cancelled = JobDetail { done: (16.0 * MB) as u64, ..cancelled };
    let kinds = every_kind();
    let last_kind = kinds.done.len() - 1;
    vec![
        ("home-installing", tab(&busy(), Some(0))),
        ("home-sliding", sliding()),
        ("home-waiting", tab(&busy(), Some(1))),
        ("home-downloading", stepped(stepping(Label::JobDownloading, "Checkpoint", 0.45, 22.4 * MB), 0)),
        ("home-unpacking", stepped(stepping(Label::JobUnpacking, "Checkpoint", 0.71, 61.0 * MB), 1)),
        ("home-asking", stepped(asking("Checkpoint", 22.4 * MB), 0)),
        ("home-asking-closed", stepped(asking("Checkpoint", 22.4 * MB), 1)),
        ("home-ends", tab(&every_end(), None)),
        ("home-ends-open", tab(&every_end(), Some(1))),
        ("home-failed", tab(&after_failure(), Some(1))),
        ("home-done", tab(&after_failure(), Some(0))),
        ("home-odd", tab(&odd_ones(), Some(0))),
        ("home-items", tab(&odd_ones(), Some(1))),
        ("home-paused", tab(&odd_ones(), Some(2))),
        ("home-unfinished", scrolled(&odd_ones(), Some(4), i32::MAX)),
        ("home-long", tab(&long_names(), Some(0))),
        ("home-long-failed", scrolled(&long_names(), Some(3), i32::MAX)),
        ("home-figures", lone(widest())),
        ("home-kinds", tab(&kinds, None)),
        ("home-kinds-end", scrolled(&kinds, Some(last_kind), i32::MAX)),
        ("home-scan", lone(scan)),
        ("home-installs", tab(&installs(), Some(0))),
        ("home-warned", lone(warned())),
        ("home-lost", lone(lost())),
        ("home-undoable", lone(undoable())),
        ("home-cancelled", lone(cancelled)),
        ("home-empty", tab(&Jobs::default(), None)),
        (
            "home-planned",
            with(tab(&busy(), Some(0)), |tab| tab.when_done = when_done(Label::WhenDonePowerOff, true, true)),
        ),
    ]
}
