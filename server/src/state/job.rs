//! A job: its kind and what it works on.

use lang::{Label, Locale, capitalized};

use crate::config::Check;
use crate::paths;

/// What a job does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Upload,
    /// An upload over a file already there.
    Replace,
    Download,
    Install,
    /// An install waiting for the one running.
    Queued,
    Copy,
    Move,
    Delete,
    /// Files and folders added up.
    Measure,
    Extract,
    /// A cartridge image made into a CIA.
    Convert,
    /// The card written and read back for its speed.
    CardTest,
    /// The installed titles read, then the card's homebrew and games.
    TitleScan,
    /// The update check: the app, or a table.
    Check,
    /// A title's parts removed from the console.
    Uninstall,
    /// A name changed at once, listed to undo.
    Rename,
    /// A folder made where none was.
    NewFolder,
    /// Files brought back from the undo space.
    Undo,
    /// The undo space emptied or tidied.
    Clear,
    /// A game's save data copied to a backup.
    Backup,
    /// A backup written over a game's save data.
    Restore,
    /// A title's icon or ExeFS files copied to the card.
    Export,
}

impl Kind {
    /// Every kind, in the order declared.
    pub const ALL: [Kind; 22] = [
        Kind::Upload,
        Kind::Replace,
        Kind::Download,
        Kind::Install,
        Kind::Queued,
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

    /// The kind `key` names, as `as_str` writes it.
    pub fn of(key: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.as_str() == key)
    }

    /// Its key, as `/:api/transfers` sends it.
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Upload => "upload",
            Kind::Replace => "replace",
            Kind::Download => "download",
            Kind::Install => "install",
            Kind::Queued => "queued",
            Kind::Copy => "copy",
            Kind::Move => "move",
            Kind::Delete => "delete",
            Kind::Measure => "measure",
            Kind::Extract => "extract",
            Kind::Convert => "convert",
            Kind::CardTest => "card_test",
            Kind::TitleScan => "title_scan",
            Kind::Check => "check",
            Kind::Uninstall => "uninstall",
            Kind::Rename => "rename",
            Kind::NewFolder => "new_folder",
            Kind::Undo => "undo",
            Kind::Clear => "clear",
            Kind::Backup => "backup",
            Kind::Restore => "restore",
            Kind::Export => "export",
        }
    }

    /// Work on the card's files, listed under one label.
    pub fn is_file_work(self) -> bool {
        matches!(
            self,
            Kind::Copy
                | Kind::Move
                | Kind::Delete
                | Kind::Measure
                | Kind::Extract
                | Kind::Convert
                | Kind::CardTest
                | Kind::Rename
                | Kind::NewFolder
                | Kind::Undo
                | Kind::Clear
                | Kind::Backup
                | Kind::Restore
                | Kind::Export
        )
    }

    pub fn is_scan(self) -> bool {
        self == Kind::TitleScan
    }

    /// Whether its numbers can be bytes, not titles or steps.
    pub fn can_count_bytes(self) -> bool {
        !self.is_scan() && self != Kind::Check
    }

    /// Background work whose last run stands for the earlier ones.
    pub fn repeats(self) -> bool {
        self.is_scan() || self == Kind::Check
    }

    /// Its group's word, the API's `kind` before kinds split.
    pub fn group(self) -> &'static str {
        match self {
            _ if self.is_file_work() => "files",
            _ if self.is_scan() => "scan",
            Kind::Replace => Kind::Upload.as_str(),
            _ => self.as_str(),
        }
    }

    /// Whether its tag names the action, its text the path.
    pub fn names_action(self) -> bool {
        matches!(
            self,
            Kind::Upload
                | Kind::Replace
                | Kind::Download
                | Kind::Delete
                | Kind::Copy
                | Kind::Move
                | Kind::Rename
                | Kind::NewFolder
        )
    }

    /// Its title around the subject; without one, the subject alone.
    fn label(self) -> Option<Label> {
        match self {
            Kind::Copy => Some(Label::JobCopy),
            Kind::Move => Some(Label::JobMove),
            Kind::Delete => Some(Label::JobDelete),
            Kind::Measure => Some(Label::JobMeasure),
            Kind::Extract => Some(Label::JobExtract),
            Kind::Convert => Some(Label::JobConvert),
            Kind::TitleScan => Some(Label::JobTitles),
            Kind::Rename => Some(Label::JobRename),
            Kind::Undo => Some(Label::JobUndo),
            Kind::Clear => Some(Label::JobClear),
            Kind::Backup => Some(Label::JobBackup),
            Kind::Restore => Some(Label::JobRestore),
            Kind::Export => Some(Label::JobExport),
            Kind::Upload
            | Kind::Replace
            | Kind::Check
            | Kind::Download
            | Kind::Install
            | Kind::Queued
            | Kind::CardTest
            | Kind::NewFolder
            | Kind::Uninstall => None,
        }
    }
}

/// Running kinds in the order a line counts them.
const RUNNING: [Label; 7] = [
    Label::RunningUploads,
    Label::RunningDownloads,
    Label::RunningInstalls,
    Label::RunningRemovals,
    Label::RunningFileJobs,
    Label::RunningScans,
    Label::RunningChecks,
];

impl Kind {
    /// How a line counts it, such as "2 uploads".
    fn counted(self) -> Label {
        match self {
            Kind::Upload | Kind::Replace => Label::RunningUploads,
            Kind::Download => Label::RunningDownloads,
            Kind::Install | Kind::Queued => Label::RunningInstalls,
            Kind::Uninstall => Label::RunningRemovals,
            Kind::Copy
            | Kind::Move
            | Kind::Delete
            | Kind::Measure
            | Kind::Extract
            | Kind::Convert
            | Kind::CardTest
            | Kind::Rename
            | Kind::NewFolder
            | Kind::Undo
            | Kind::Clear
            | Kind::Backup
            | Kind::Restore
            | Kind::Export => Label::RunningFileJobs,
            Kind::TitleScan => Label::RunningScans,
            Kind::Check => Label::RunningChecks,
        }
    }
}

/// `kinds` counted, such as "2 uploads, 1 install".
pub fn running(kinds: impl IntoIterator<Item = Kind>, locale: Locale) -> String {
    let counted: Vec<Label> = kinds.into_iter().map(Kind::counted).collect();
    let count = |label: &Label| counted.iter().filter(|kind| *kind == label).count();
    let parts: Vec<String> = RUNNING
        .iter()
        .map(|label| (label, count(label)))
        .filter(|(_, n)| *n > 0)
        .map(|(label, n)| locale.counted(*label, n))
        .collect();
    locale.language.join(Label::ListPair, &parts)
}

/// What a job works on, put in words when shown.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Subject {
    /// A file or folder by its whole path.
    Path(String),
    /// A file by its name alone, such as a package.
    Name(String),
    /// Files and folders, by how many.
    Items(usize),
    /// Files and folders sharing one folder, by how many.
    InFolder { folder: String, count: usize },
    /// A title by its shown name.
    Title(String),
    /// Titles whose install never finished.
    PendingTitles,
    /// Tickets of titles installed nowhere.
    UnusedTickets,
    /// Mods folders of games installed nowhere.
    UnusedMods,
    /// Bytes made up to measure a speed.
    SpeedTest,
    /// The update check a check job runs.
    Check(Check),
    /// The undo space as a whole.
    UndoSpace,
    /// Nothing beyond its kind.
    None,
}

impl Subject {
    /// The one source by its path, else how many, where.
    pub fn of(sources: &[String]) -> Subject {
        match sources {
            [one] => Subject::Path(one.clone()),
            [first, rest @ ..] if rest.iter().all(|path| paths::parent(path) == paths::parent(first)) => {
                Subject::InFolder { folder: paths::parent(first).to_string(), count: sources.len() }
            }
            many => Subject::Items(many.len()),
        }
    }

    /// Such as "a.cia" or "3 items".
    pub fn text(&self, locale: Locale) -> String {
        let language = locale.language;
        match self {
            Subject::Path(path) => paths::name(path).to_string(),
            Subject::Name(name) | Subject::Title(name) => name.clone(),
            Subject::Items(n) | Subject::InFolder { count: n, .. } => locale.counted(Label::CountItems, *n),
            Subject::PendingTitles => language.text(Label::MenuPending).to_string(),
            Subject::UnusedTickets => language.text(Label::JobUnusedTickets).to_string(),
            Subject::UnusedMods => language.text(Label::JobUnusedMods).to_string(),
            Subject::SpeedTest => language.text(Label::JobSpeedTest).to_string(),
            Subject::Check(Check::App) => language.text(Label::JobCheckApp).to_string(),
            Subject::Check(Check::List) => language.text(Label::JobCheck).to_string(),
            Subject::Check(Check::Games) => language.text(Label::JobGames).to_string(),
            Subject::UndoSpace => language.text(Label::JobUndoSpace).to_string(),
            Subject::None => String::new(),
        }
    }
}

/// Which checks run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Checks([bool; Check::ALL.len()]);

impl Checks {
    pub const ALL: Checks = Checks([true; Check::ALL.len()]);

    /// The checks `runs` keeps; none when it keeps none.
    pub fn of(runs: impl Fn(Check) -> bool) -> Option<Checks> {
        let checks = Check::ALL.map(runs);
        checks.contains(&true).then_some(Checks(checks))
    }

    /// Whether `check` runs.
    pub fn has(self, check: Check) -> bool {
        self.each().any(|kept| kept == check)
    }

    /// The checks that run, in `Check::ALL`'s order.
    pub fn each(self) -> impl Iterator<Item = Check> {
        Check::ALL.into_iter().zip(self.0).filter_map(|(check, runs)| runs.then_some(check))
    }
}

/// A job: what it does, and to what.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Job {
    pub kind: Kind,
    pub subject: Subject,
}

impl Job {
    pub fn new(kind: Kind, subject: Subject) -> Job {
        Job { kind, subject }
    }

    /// Whether it installs or removes titles, or waits to.
    pub fn changes_titles(&self) -> bool {
        matches!(self.kind, Kind::Install | Kind::Queued | Kind::Uninstall)
    }

    /// Whether it removes unused tickets.
    pub fn removes_tickets(&self) -> bool {
        self.subject == Subject::UnusedTickets
    }

    /// Whether it clashes with wrapper installs or batch updates.
    pub fn is_wrapper_conflict(&self) -> bool {
        matches!(self.kind, Kind::Install | Kind::Uninstall) || self.removes_tickets()
    }

    /// The whole path it reads or writes, if any.
    pub fn path(&self) -> Option<&str> {
        if let Subject::Path(path) = &self.subject { Some(path) } else { None }
    }

    /// The package an install, running or waiting, is for.
    pub fn package(&self) -> Option<&str> {
        match (self.kind, &self.subject) {
            (Kind::Install | Kind::Queued, Subject::Name(name)) => Some(name),
            _ => None,
        }
    }

    /// Its name in the job list: "Copy 3 items".
    pub fn title(&self, locale: Locale) -> String {
        let subject = self.subject.text(locale);
        self.kind.label().map_or(subject.clone(), |label| locale.language.fill(label, &[&subject]))
    }

    /// A whole path, an action's count, else its title.
    pub fn name(&self, locale: Locale) -> String {
        match &self.subject {
            Subject::Path(path) => path.clone(),
            Subject::InFolder { folder, .. } if self.kind.names_action() => {
                paths::join(folder, &self.subject.text(locale))
            }
            Subject::UnusedTickets | Subject::UnusedMods if self.kind.names_action() => {
                capitalized(&self.subject.text(locale))
            }
            subject if self.kind.names_action() => subject.text(locale),
            _ => self.title(locale),
        }
    }
}

impl From<Kind> for Job {
    fn from(kind: Kind) -> Job {
        Job::new(kind, Subject::None)
    }
}

#[cfg(test)]
mod tests;
