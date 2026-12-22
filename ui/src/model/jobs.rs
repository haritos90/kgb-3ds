//! A job's kind, row and card.

use super::{Line, Tone};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Upload,
    /// An upload over a file already there.
    Replace,
    Download,
    /// A title not installed before.
    Install,
    /// A title moved to a newer version.
    Update,
    /// A title moved to an older version.
    Downgrade,
    Queued,
    Hash,
    /// Other work on files, such as an extract.
    Files,
    Delete,
    Copy,
    Move,
    Rename,
    /// A folder made where none was.
    NewFolder,
    /// The `/3ds` folder read for `.3dsx` files.
    Scan,
    /// The update check: the app and the homebrew table.
    Check,
    /// A title's parts removed from the console.
    Uninstall,
}

impl Kind {
    pub const ALL: [Kind; 17] = [
        Kind::Upload,
        Kind::Replace,
        Kind::Download,
        Kind::Install,
        Kind::Update,
        Kind::Downgrade,
        Kind::Queued,
        Kind::Hash,
        Kind::Files,
        Kind::Delete,
        Kind::Copy,
        Kind::Move,
        Kind::Rename,
        Kind::NewFolder,
        Kind::Scan,
        Kind::Check,
        Kind::Uninstall,
    ];
}

/// What a job's done and total count.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Counts {
    Bytes,
    Items,
    /// Installed titles read and card files looked at.
    Titles,
}

#[derive(Clone, PartialEq, Debug)]
pub struct JobDetail {
    pub kind: Kind,
    pub name: String,
    /// Kept whole after the name, such as "1.0.0 → 1.2.0".
    pub version: String,
    /// The sender, or how it ended.
    pub peer: String,
    /// Muted after the peer, such as "2 on NAND".
    pub note: String,
    pub done: u64,
    pub total: u64,
    /// Bytes per second, or items when it counts them.
    pub rate: u64,
    /// Seconds it has run, or took when finished.
    pub elapsed: u64,
    /// Seconds left.
    pub left: Option<u64>,
    /// Bytes per second, oldest first, up to 60 samples.
    pub history: Vec<u32>,
    pub peak: u32,
    pub counts: Counts,
    /// The peer's colour; `Warn` and `Bad` colour the bar too.
    pub tone: Tone,
    /// Matches a scan found.
    pub found: u64,
    /// What to do after it ended; takes the graph's place.
    pub advice: Vec<Line>,
}

/// The size a row shows under its note, in bytes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RowSize {
    /// A job that counts items, or has no size yet.
    None,
    /// What the job moves or made.
    Whole,
    /// Done of the whole, or done alone if wide.
    Progress,
}

#[derive(Clone, PartialEq, Debug)]
pub struct JobRow {
    pub kind: Kind,
    /// A path's folders, slash kept; empty for a name alone.
    pub folder: String,
    pub name: String,
    /// Kept whole after the name, such as "1.0.0 → 1.2.0".
    pub version: String,
    pub done: u64,
    /// Zero when unknown.
    pub total: u64,
    /// Right-hand text, such as "41% · 17:40" or "Next".
    pub note: String,
    /// The note's colour; `Warn` and `Bad` colour the bar too.
    pub tone: Tone,
    pub size: RowSize,
    /// When it ended; empty while running or unknown.
    pub when: String,
}

/// An Activity line: a section's heading, or a job.
#[derive(Clone, PartialEq, Debug)]
pub enum JobLine {
    /// Such as "Active" and how many rows it holds.
    Section {
        name: String,
        count: usize,
    },
    Job(JobRow),
}

impl JobLine {
    /// The job's row; none for a heading.
    pub fn job(&self) -> Option<&JobRow> {
        match self {
            JobLine::Job(row) => Some(row),
            JobLine::Section { .. } => None,
        }
    }
}
