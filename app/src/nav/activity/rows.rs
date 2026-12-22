//! How Activity's rows and cards show jobs, running or finished.

#[cfg(test)]
mod tests;

use server::failure::Fault;
use server::state::sections::Section;
use server::state::{
    Finished, FinishedInstall, FinishedJob, InstallKind, Job, JobEnd, Kind as JobKind, Outcome, SaveNote, Transfer,
    Unfinished, Versions,
};
use server::time::Formats;
use server::titles::dsiware;
use ui::Label;
use ui::lang::capitalized;
use ui::model::{Counts, JobDetail, JobRow, Kind, Line, RowSize, Tone};
use ui::screens;

use crate::language;
use crate::view::Rates;

fn job_kind(kind: JobKind, versions: &Versions) -> Kind {
    match kind {
        JobKind::Install => install_kind(versions),
        JobKind::Queued => Kind::Queued,
        JobKind::Upload => Kind::Upload,
        JobKind::Replace => Kind::Replace,
        JobKind::Download => Kind::Download,
        JobKind::Hash => Kind::Hash,
        JobKind::Delete => Kind::Delete,
        JobKind::Copy => Kind::Copy,
        JobKind::Move => Kind::Move,
        JobKind::Rename => Kind::Rename,
        JobKind::NewFolder => Kind::NewFolder,
        JobKind::Measure
        | JobKind::Extract
        | JobKind::Convert
        | JobKind::CardTest
        | JobKind::Undo
        | JobKind::Clear
        | JobKind::Backup
        | JobKind::Restore
        | JobKind::Export => Kind::Files,
        JobKind::TitleScan => Kind::Scan,
        JobKind::Check => Kind::Check,
        JobKind::Uninstall => Kind::Uninstall,
    }
}

/// A link install shows Download until saved on card.
fn transfer_kind(transfer: &Transfer) -> Kind {
    if transfer.fills_part() { Kind::Download } else { job_kind(transfer.job().kind, &transfer.versions()) }
}

fn install_kind(versions: &Versions) -> Kind {
    match versions.kind() {
        InstallKind::Install => Kind::Install,
        InstallKind::Update => Kind::Update,
        InstallKind::Downgrade => Kind::Downgrade,
    }
}

/// An install's version part: the change, or the new version.
fn version_part(versions: &Versions) -> String {
    versions.text(language::current())
}

/// A row's folders, slash kept, and name: a path split.
fn shown_parts(job: &Job, versions: &Versions) -> (String, String) {
    let locale = language::locale();
    let whole = match job.kind {
        JobKind::Install => return (String::new(), versions.title(&job.title(locale)).to_string()),
        kind if kind.names_action() || kind == JobKind::Hash => job.name(locale),
        _ => return (String::new(), job.title(locale)),
    };
    match whole.rfind('/') {
        Some(at) => (whole[..=at].to_string(), whole[at + 1..].to_string()),
        None => (String::new(), whole),
    }
}

/// A job's name as listed, its folders left out.
pub(super) fn shown_name(job: &Job, versions: &Versions) -> String {
    shown_parts(job, versions).1
}

/// A finished install, named by what it did.
fn installed_name(finished_install: &FinishedInstall) -> String {
    finished_install.text(language::current())
}

fn tone(outcome: Outcome) -> Tone {
    match outcome {
        Outcome::Success => Tone::Good,
        Outcome::Warning => Tone::Warn,
        Outcome::Failure => Tone::Bad,
        Outcome::Neutral => Tone::Muted,
    }
}

/// How many titles on NAND went without a date.
fn left_out(skipped: u32) -> String {
    if skipped == 0 { String::new() } else { language::fill(Label::JobOnNand, &[&language::count(u64::from(skipped))]) }
}

/// What a job's numbers count.
fn counts(kind: JobKind, counts_items: bool) -> Counts {
    match kind {
        JobKind::TitleScan => Counts::Titles,
        JobKind::Uninstall => Counts::Bytes,
        JobKind::Check => Counts::Items,
        _ if counts_items => Counts::Items,
        _ => Counts::Bytes,
    }
}

/// "1 of 2", of items done.
fn steps(done: u64, total: u64) -> String {
    language::fill(Label::PositionOf, &[&language::count(done), &language::count(total)])
}

pub(super) fn job_row(transfer: &Transfer) -> JobRow {
    let (done, total) = (transfer.done(), transfer.total());
    let left = transfer.time_left();
    let note = match (done.min(total) * 100).checked_div(total) {
        _ if transfer.is_cancelled() => language::string(Label::JobCancelling),
        _ if transfer.is_reconnecting() => language::string(Label::JobReconnecting),
        _ if transfer.is_queued() => language::string(Label::JobQueued),
        _ if transfer.job().kind == JobKind::Queued || transfer.is_held() => language::string(Label::JobWaiting),
        _ if transfer.job().kind == JobKind::Check => steps(done, total),
        Some(pct) if left.is_stalled => {
            language::fill(Label::JobPercentLeft, &[&pct.to_string(), &language::string(Label::JobStalled)])
        }
        Some(pct) if left.seconds.is_some() => language::fill(
            Label::JobPercentLeft,
            &[&pct.to_string(), &screens::clock(left.seconds.unwrap_or_default())],
        ),
        Some(pct) => language::fill(Label::PercentSmall, &[&pct.to_string()]),
        None => String::new(),
    };
    let (kind, (folder, name)) = (transfer_kind(transfer), shown_parts(transfer.job(), &transfer.versions()));
    let waiting = transfer.is_queued() || transfer.is_held() || transfer.job().kind == JobKind::Queued;
    let size = match (transfer.counts_bytes(), waiting) {
        (false, _) => RowSize::None,
        (true, true) => RowSize::Whole,
        (true, false) => RowSize::Progress,
    };
    JobRow {
        kind,
        folder,
        name,
        version: version_part(&transfer.versions()),
        done,
        total,
        note,
        tone: if transfer.is_reconnecting() { Tone::Warn } else { Tone::Muted },
        size,
        when: String::new(),
    }
}

/// Completion time on `now`'s day, or date and time.
fn when_text(ended_at: Option<u64>, (formats, now): (Formats, u64)) -> String {
    ended_at.map_or_default(|at| language::recent(at, now, formats))
}

/// How an install ended, in a word.
fn install_ending(outcome: Outcome) -> String {
    language::string(match outcome {
        Outcome::Success => Label::JobOk,
        Outcome::Neutral => Label::JobCancelled,
        Outcome::Warning => Label::JobWarning,
        Outcome::Failure => Label::JobFailed,
    })
}

fn recent_row(finished_install: &FinishedInstall, clock: (Formats, u64)) -> JobRow {
    let (kind, name, version) = (
        install_kind(&finished_install.versions),
        installed_name(finished_install),
        version_part(&finished_install.versions),
    );
    let (note, tone) = (install_ending(finished_install.outcome()), tone(finished_install.outcome()));
    let (done, total, folder) = (finished_install.size, finished_install.size, String::new());
    let when = when_text(finished_install.ended_at, clock);
    JobRow { kind, folder, name, version, done, total, note, tone, size: RowSize::Whole, when }
}

/// How a job ended, for its row or its card.
fn ending(end: &JobEnd, is_card: bool) -> String {
    match end {
        JobEnd::Done => language::string(Label::JobOk),
        JobEnd::Cancelled => language::string(Label::JobCancelled),
        JobEnd::Failed(fault) | JobEnd::Warned(fault) if is_card => language::cause(fault),
        JobEnd::Failed(_) => language::string(Label::JobFailed),
        JobEnd::Warned(_) => language::string(Label::JobWarning),
        JobEnd::Newer(version) if is_card => {
            language::fill(Label::JobAvailable, &[&format!("{} {version}", server::NAME)])
        }
        JobEnd::Newer(version) => language::fill(Label::JobAvailable, &[version]),
        JobEnd::Ready => language::string(Label::JobReady),
    }
}

fn ended_row(finished_job: &FinishedJob, clock: (Formats, u64)) -> JobRow {
    let (note, tone) = (ending(&finished_job.end, false), tone(finished_job.outcome()));
    let (kind, (folder, name)) =
        (job_kind(finished_job.job.kind, &Versions::default()), shown_parts(&finished_job.job, &Versions::default()));
    let (done, total) = (finished_job.done, finished_job.total);
    let size = if finished_job.counts_bytes() { RowSize::Whole } else { RowSize::None };
    let when = when_text(finished_job.ended_at, clock);
    JobRow { kind, folder, name, version: String::new(), done, total, note, tone, size, when }
}

fn ended_detail(finished_job: &FinishedJob) -> JobDetail {
    JobDetail {
        kind: job_kind(finished_job.job.kind, &Versions::default()),
        name: shown_name(&finished_job.job, &Versions::default()),
        version: String::new(),
        peer: ending(&finished_job.end, true),
        note: if finished_job.undo.is_some() {
            language::string(Label::JobUndoable)
        } else {
            left_out(finished_job.skipped)
        },
        done: finished_job.done,
        total: finished_job.total,
        rate: 0,
        elapsed: finished_job.took.as_secs(),
        left: None,
        history: Vec::new(),
        peak: 0,
        counts: counts(finished_job.job.kind, finished_job.counts_items),
        tone: tone(finished_job.outcome()),
        found: u64::from(finished_job.found),
        advice: if let JobEnd::Failed(fault) = &finished_job.end { vec![advice(fault)] } else { Vec::new() },
    }
}

pub(super) fn finished_row(finished: &Finished, clock: (Formats, u64)) -> JobRow {
    match finished {
        Finished::Install(finished_install) => recent_row(finished_install, clock),
        Finished::Job(finished_job) => ended_row(finished_job, clock),
    }
}

pub(super) fn finished_detail(finished: &Finished) -> JobDetail {
    match finished {
        Finished::Install(finished_install) => recent_detail(finished_install),
        Finished::Job(finished_job) => ended_detail(finished_job),
    }
}

fn save_note(finished_install: &FinishedInstall) -> String {
    match finished_install.save {
        SaveNote::Kept => language::string(Label::JobSaveKept),
        SaveNote::Restored => language::string(Label::JobSaveRestored),
        SaveNote::BackupKept if finished_install.warning.is_none() => language::string(Label::JobSaveBackupKept),
        SaveNote::None | SaveNote::BackupKept => String::new(),
    }
}

/// The way out of `fault`.
fn advice(fault: &Fault) -> Line {
    Line::alone(capitalized(fault.failure.fix(language::current())), Tone::Plain)
}

/// A failure's way out, then what a package warned of.
fn recent_advice(finished_install: &FinishedInstall) -> Vec<Line> {
    let FinishedInstall { failure, warning, dsiware, needs_seed, .. } = finished_install;
    let Some(fault) = failure.as_ref().filter(|_| finished_install.outcome() == Outcome::Failure) else {
        return warning.iter().map(advice).collect();
    };
    let warned = match (warning, dsiware) {
        (Some(warning), _) => Some(capitalized(&language::cause(warning))),
        (None, Some(held)) => Some(dsiware::words(*held, language::locale())),
        (None, None) => needs_seed.then(|| language::string(Label::PromptNeedsSeed)),
    };
    [advice(fault)].into_iter().chain(warned.map(|text| Line::alone(text, Tone::Warn))).collect()
}

fn recent_detail(finished_install: &FinishedInstall) -> JobDetail {
    let outcome = finished_install.outcome();
    let extra = match (&finished_install.warning, finished_install.dsiware, finished_install.needs_seed) {
        (Some(_), Some(held), _) => dsiware::words(held, language::locale()),
        (Some(_), None, true) => language::string(Label::PromptNeedsSeed),
        _ => String::new(),
    };
    JobDetail {
        kind: install_kind(&finished_install.versions),
        name: finished_install.versions.title(&finished_install.name).to_string(),
        version: version_part(&finished_install.versions),
        peer: match (
            &finished_install.failure,
            &finished_install.warning,
            finished_install.dsiware,
            finished_install.needs_seed,
        ) {
            (Some(fault), ..) if outcome == Outcome::Failure => language::cause(fault),
            (None, Some(fault), ..) => language::cause(fault),
            (None, None, Some(held), _) => dsiware::words(held, language::locale()),
            (None, None, None, true) => language::string(Label::PromptNeedsSeed),
            _ => install_ending(outcome),
        },
        note: match (extra.is_empty(), save_note(finished_install)) {
            (false, save) if !save.is_empty() => format!("{extra} · {save}"),
            (false, _) => extra,
            (true, save) => save,
        },
        done: finished_install.size,
        total: finished_install.size,
        rate: 0,
        elapsed: finished_install.took.as_secs(),
        left: None,
        history: Vec::new(),
        peak: 0,
        counts: Counts::Bytes,
        tone: tone(outcome),
        found: 0,
        advice: recent_advice(finished_install),
    }
}

/// A finished row's name, as its card heads it.
pub(super) fn finished_name(finished: &Finished) -> String {
    match finished {
        Finished::Job(finished_job) => shown_name(&finished_job.job, &Versions::default()),
        Finished::Install(finished_install) => finished_install.versions.title(&finished_install.name).to_string(),
    }
}

/// A running or queued job's card, with its speed `history`.
pub(super) fn transfer_detail(transfer: &Transfer, rates: &Rates, history: Vec<u32>) -> JobDetail {
    let (done, total) = (transfer.done(), transfer.total());
    let rate = rates.get(transfer.id());
    let is_reconnecting = transfer.is_reconnecting();
    let note = if transfer.skipped() > 0 {
        left_out(transfer.skipped())
    } else if let Some(held) = transfer.dsiware() {
        dsiware::words(held, language::locale())
    } else if transfer.needs_seed() {
        language::string(Label::PromptNeedsSeed)
    } else {
        String::new()
    };
    JobDetail {
        kind: transfer_kind(transfer),
        name: shown_name(transfer.job(), &transfer.versions()),
        version: version_part(&transfer.versions()),
        peer: if is_reconnecting { language::string(Label::JobReconnecting) } else { String::new() },
        note,
        done,
        total,
        rate: rate as u64,
        elapsed: transfer.started().elapsed().as_secs(),
        left: transfer.time_left().seconds,
        peak: history.iter().copied().max().unwrap_or(0),
        history,
        counts: counts(transfer.job().kind, transfer.counts_items()),
        tone: if is_reconnecting { Tone::Warn } else { Tone::Muted },
        found: u64::from(transfer.found()),
        advice: Vec::new(),
    }
}

/// What a kept download waits for: Resume, or its link.
fn waits_for(kept: &Unfinished) -> String {
    language::string(if kept.full.is_some() { Label::JobUnfinished } else { Label::JobSendAgain })
}

/// A kept download: what it holds of the whole.
pub(super) fn unfinished_row(kept: &Unfinished) -> JobRow {
    let (folder, version, name) = (String::new(), String::new(), kept.name.clone());
    let (done, total, note) = (kept.held, kept.total, waits_for(kept));
    let when = String::new();
    JobRow {
        kind: Kind::Download,
        folder,
        name,
        version,
        done,
        total,
        note,
        tone: Tone::Warn,
        size: RowSize::Progress,
        when,
    }
}

pub(super) fn unfinished_detail(kept: &Unfinished) -> JobDetail {
    JobDetail {
        kind: Kind::Download,
        name: kept.name.clone(),
        version: String::new(),
        peer: waits_for(kept),
        note: String::new(),
        done: kept.held,
        total: kept.total,
        rate: 0,
        elapsed: 0,
        left: None,
        history: Vec::new(),
        peak: 0,
        counts: Counts::Bytes,
        tone: Tone::Warn,
        found: 0,
        advice: Vec::new(),
    }
}

/// A section's heading.
pub(super) fn section_name(section: Section) -> String {
    language::string(match section {
        Section::Active => Label::SectionActive,
        Section::Queued => Label::SectionQueued,
        Section::Done => Label::SectionDone,
    })
}
