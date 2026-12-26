//! How the list words its jobs, running or finished.

#[cfg(test)]
mod tests;

use server::failure::Fault;
use server::paths;
use server::state::sections::{Row, Section};
use server::state::{
    Finished, FinishedInstall, FinishedJob, InstallKind, Job, JobEnd, Kind as JobKind, Outcome, Phase, SaveNote,
    StepKind, Subject, Transfer, Unfinished, Versions,
};
use server::time::Formats;
use server::titles::dsiware;
use ui::Label;
use ui::model::{Counts, JobDetail, JobRow, Kind, Line, Stage, Tone};
use ui::screens::{NameRoom, file_name, job_words};

use crate::language;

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
fn shown_name(job: &Job, versions: &Versions) -> String {
    shown_parts(job, versions).1
}

/// `shown` in `room`; a file's name keeps its ending.
fn within(job: &Job, shown: String, room: NameRoom) -> String {
    let is_file = match &job.subject {
        Subject::Path(path) => shown.ends_with(paths::name(path)),
        Subject::Name(name) => shown.ends_with(name.as_str()),
        _ => false,
    };
    if is_file { file_name(&shown, room) } else { shown }
}

/// A job's name as the question about it shows it.
pub(super) fn asked_name(transfer: &Transfer) -> String {
    let job = transfer.job();
    within(job, shown_name(job, &transfer.versions()), NameRoom::Heading)
}

/// The title alone; its label and versions stand beside it.
fn installed_name(install: &FinishedInstall) -> String {
    install.versions.title(&install.name).to_string()
}

fn tone(outcome: Outcome) -> Tone {
    match outcome {
        Outcome::Success => Tone::Good,
        Outcome::Neutral => Tone::Muted,
        Outcome::Warning => Tone::Warn,
        Outcome::Failure => Tone::Bad,
    }
}

/// How many titles on NAND went without a date.
fn left_out(skipped: u32) -> Option<String> {
    (skipped > 0).then(|| language::fill(Label::JobOnNand, &[&language::count(u64::from(skipped))]))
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

/// What a script's step does, in a word.
fn step_name(step: StepKind) -> Label {
    match step {
        StepKind::Download => Label::JobDownloading,
        StepKind::Unpack => Label::JobUnpacking,
        StepKind::Install => Label::JobInstalling,
    }
}

/// Its step, its share, or both, as far as known.
fn progress(transfer: &Transfer) -> String {
    let share = transfer.share().map(|share| language::fill(Label::PercentSmall, &[&share.to_string()]));
    match (transfer.step().map(|step| language::string(step_name(step))), share) {
        (Some(step), Some(share)) => language::fill(Label::JobStepShare, &[&step, &share]),
        (step, share) => step.or(share).unwrap_or_default(),
    }
}

/// How far `transfer` is, or what holds it back.
fn standing(transfer: &Transfer) -> (String, Tone) {
    let (done, total) = (transfer.done(), transfer.total());
    let word = |label: Label, tone: Tone| (language::string(label), tone);
    match transfer.phase() {
        Phase::Stopping => word(Label::JobCancelling, Tone::Muted),
        Phase::Waiting if transfer.counts_bytes() && total > 0 && done == 0 => (language::size(total), Tone::Muted),
        Phase::Waiting => word(Label::JobWaiting, Tone::Muted),
        Phase::Running if transfer.is_asking() => word(Label::JobNeedsAnswer, Tone::Warn),
        Phase::Running if transfer.is_reconnecting() => word(Label::JobReconnecting, Tone::Warn),
        Phase::Running if matches!(transfer.job().kind, JobKind::Check | JobKind::TitleScan) => {
            (steps(done, total), Tone::Plain)
        }
        Phase::Running if transfer.time_left().is_stalled => word(Label::JobStalled, Tone::Warn),
        Phase::Running => (progress(transfer), Tone::Plain),
    }
}

/// What a Store run does now, in its app's row.
pub(in crate::nav) fn doing(run: Option<&Transfer>) -> Line {
    let Some(run) = run.filter(|run| run.phase() != Phase::Waiting) else {
        return Line::new(language::string(Label::JobQueued), Tone::Muted);
    };
    let (word, tone) = standing(run);
    // A script that only moves files names no step.
    Line::new(if word.is_empty() { language::string(Label::JobInstalling) } else { word }, tone)
}

fn transfer_row(transfer: &Transfer, id: usize) -> JobRow {
    let versions = transfer.versions();
    let ((folder, name), (note, tone)) = (shown_parts(transfer.job(), &versions), standing(transfer));
    let (kind, version) = (transfer_kind(transfer), version_part(&versions));
    JobRow { id, kind, folder, name, version, note, tone, is_over: false }
}

/// How a job ended, in a word.
fn ending(outcome: Outcome) -> String {
    language::string(match outcome {
        Outcome::Success => Label::JobOk,
        Outcome::Neutral => Label::JobCancelled,
        Outcome::Warning => Label::JobWarning,
        Outcome::Failure => Label::JobFailed,
    })
}

fn installed_row(install: &FinishedInstall, id: usize) -> JobRow {
    JobRow {
        id,
        kind: install_kind(&install.versions),
        folder: String::new(),
        name: installed_name(install),
        version: version_part(&install.versions),
        note: ending(install.outcome()),
        tone: tone(install.outcome()),
        is_over: true,
    }
}

/// What an update check or download came to.
fn news(end: &JobEnd) -> String {
    match end {
        JobEnd::Newer(version) => language::fill(Label::JobAvailable, &[version]),
        JobEnd::Ready => language::string(Label::JobReady),
        JobEnd::Done | JobEnd::Cancelled | JobEnd::Dropped(_) | JobEnd::Failed(_) | JobEnd::Warned(_) => String::new(),
    }
}

fn ended_row(job: &FinishedJob, id: usize) -> JobRow {
    let (folder, name) = shown_parts(&job.job, &Versions::default());
    let kind = job_kind(job.job.kind, &Versions::default());
    // Even a check that warns has failed.
    let note = match job.end {
        JobEnd::Failed(_) => ending(Outcome::Failure),
        _ => ending(job.outcome()),
    };
    JobRow { id, kind, folder, name, version: news(&job.end), note, tone: tone(job.outcome()), is_over: true }
}

/// What a kept download waits for: Resume, or its link.
fn waits_for(kept: &Unfinished) -> String {
    language::string(if kept.full.is_some() { Label::JobUnfinished } else { Label::JobSendAgain })
}

fn unfinished_row(kept: &Unfinished, id: usize) -> JobRow {
    let (folder, version) = (String::new(), String::new());
    JobRow {
        id,
        kind: Kind::Download,
        folder,
        name: kept.name.clone(),
        version,
        note: waits_for(kept),
        tone: Tone::Warn,
        is_over: false,
    }
}

/// A job's line while another one is selected.
pub(super) fn row(row: Row<'_>, id: usize) -> JobRow {
    match row {
        Row::Transfer(transfer) => transfer_row(transfer, id),
        Row::Finished(Finished::Install(install)) => installed_row(install, id),
        Row::Finished(Finished::Job(job)) => ended_row(job, id),
        Row::Unfinished(kept) => unfinished_row(kept, id),
    }
}

/// What a package asks for beyond its install.
fn package_words(dsiware: Option<usize>, needs_seed: bool, tone: Tone) -> Vec<Line> {
    let held = dsiware.map(|held| dsiware::words(held, language::locale()));
    let seed = needs_seed.then(|| language::string(Label::PromptNeedsSeed));
    [held, seed].into_iter().flatten().map(|text| Line::new(text, tone)).collect()
}

fn transfer_words(transfer: &Transfer) -> Vec<Line> {
    let mut words = package_words(transfer.dsiware(), transfer.needs_seed(), Tone::Muted);
    if let Some(text) = left_out(transfer.skipped()) {
        words.insert(0, Line::new(text, Tone::Muted));
    }
    words
}

/// Why it went wrong, then the way out.
fn fault_words(fault: &Fault, tone: Tone) -> [Line; 2] {
    [Line::new(language::cause(fault), tone), Line::new(language::advice(fault.failure), Tone::Plain)]
}

fn save_note(install: &FinishedInstall) -> Option<Label> {
    match install.save {
        SaveNote::Kept => Some(Label::JobSaveKept),
        SaveNote::Restored => Some(Label::JobSaveRestored),
        // The warning already names the backup.
        SaveNote::BackupKept => install.warning.is_none().then_some(Label::JobSaveBackupKept),
        SaveNote::None => None,
    }
}

/// A failure, a lost old version, the warnings, its save.
fn install_words(install: &FinishedInstall) -> Vec<Line> {
    let failure = install.failure.as_ref().filter(|_| install.outcome() == Outcome::Failure);
    let mut words = Vec::new();
    for (fault, tone) in [(failure, Tone::Bad), (install.warning.as_ref(), Tone::Warn)] {
        words.extend(fault.map(|fault| fault_words(fault, tone)).into_iter().flatten());
    }
    if install.is_old_gone {
        words.push(Line::new(language::string(Label::JobOldGone), Tone::Warn));
    }
    words.extend(package_words(install.dsiware, install.needs_seed, Tone::Warn));
    words.extend(save_note(install).map(|label| Line::new(language::string(label), Tone::Muted)));
    words
}

fn ended_words(job: &FinishedJob) -> Vec<Line> {
    let tone = tone(job.outcome());
    let cause = match &job.end {
        JobEnd::Failed(fault) => fault_words(fault, tone).to_vec(),
        JobEnd::Dropped(fault) | JobEnd::Warned(fault) => vec![Line::new(language::cause(fault), tone)],
        JobEnd::Done | JobEnd::Cancelled | JobEnd::Newer(_) | JobEnd::Ready => Vec::new(),
    };
    let undoable = job.undo.map(|_| language::string(Label::JobUndoable));
    let note = undoable.or_else(|| left_out(job.skipped)).map(|text| Line::new(text, Tone::Muted));
    cause.into_iter().chain(note).collect()
}

/// `row` opened, with nothing more to tell yet.
fn opened(row: JobRow, stage: Stage, (done, total): (u64, u64), words: &[Line]) -> JobDetail {
    JobDetail {
        row,
        words: job_words(words),
        stage,
        done,
        total,
        share: None,
        counts: Counts::Bytes,
        elapsed: 0,
        left: None,
        found: 0,
        when: String::new(),
    }
}

fn transfer_detail(transfer: &Transfer, id: usize) -> JobDetail {
    let stage = match transfer.phase() {
        Phase::Waiting => Stage::Waiting,
        _ if transfer.is_asking() => Stage::Asking,
        Phase::Running | Phase::Stopping => Stage::Running,
    };
    let progress = (transfer.done(), transfer.total());
    JobDetail {
        counts: counts(transfer.job().kind, transfer.counts_items()),
        share: transfer.share().filter(|_| stage != Stage::Waiting),
        elapsed: transfer.started().elapsed().as_secs(),
        left: transfer.step_left().seconds,
        found: u64::from(transfer.found()),
        ..opened(transfer_row(transfer, id), stage, progress, &transfer_words(transfer))
    }
}

/// The time on `now`'s day, or date and time.
fn when_text(ended_at: Option<u64>, (formats, now): (Formats, u64)) -> String {
    ended_at.map_or_default(|at| language::recent(at, now, formats))
}

fn installed_detail(install: &FinishedInstall, id: usize, clock: (Formats, u64)) -> JobDetail {
    JobDetail {
        elapsed: install.took.as_secs(),
        when: when_text(install.ended_at, clock),
        ..opened(installed_row(install, id), Stage::Over, (install.size, install.size), &install_words(install))
    }
}

fn ended_detail(job: &FinishedJob, id: usize, clock: (Formats, u64)) -> JobDetail {
    JobDetail {
        counts: counts(job.job.kind, job.counts_items),
        elapsed: job.took.as_secs(),
        found: u64::from(job.found),
        when: when_text(job.ended_at, clock),
        ..opened(ended_row(job, id), Stage::Over, (job.done, job.total), &ended_words(job))
    }
}

/// The selected job: its line and everything known of it.
pub(super) fn detail(row: Row<'_>, id: usize, clock: (Formats, u64)) -> JobDetail {
    match row {
        Row::Transfer(transfer) => transfer_detail(transfer, id),
        Row::Finished(Finished::Install(install)) => installed_detail(install, id, clock),
        Row::Finished(Finished::Job(job)) => ended_detail(job, id, clock),
        Row::Unfinished(kept) => opened(unfinished_row(kept, id), Stage::Waiting, (kept.held, kept.total), &[]),
    }
}

/// A job's name alone, as its Options head it.
pub(super) fn name(row: Row<'_>) -> String {
    let room = NameRoom::Note;
    match row {
        Row::Transfer(transfer) => within(transfer.job(), shown_name(transfer.job(), &transfer.versions()), room),
        Row::Finished(Finished::Job(job)) => within(&job.job, shown_name(&job.job, &Versions::default()), room),
        Row::Finished(Finished::Install(install)) => match installed_name(install) {
            file if file == install.name => file_name(&file, room),
            title => title,
        },
        Row::Unfinished(kept) => file_name(&kept.name, room),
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
