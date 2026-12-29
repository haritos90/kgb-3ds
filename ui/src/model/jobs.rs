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
    pub const ALL: [Kind; 16] = [
        Kind::Upload,
        Kind::Replace,
        Kind::Download,
        Kind::Install,
        Kind::Update,
        Kind::Downgrade,
        Kind::Queued,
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

/// How far a job has come.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// Queued, paused, or kept to go on later.
    Waiting,
    Running,
    /// Held until a person answers.
    Asking,
    Over,
}

/// The selected job, opened in the list.
#[derive(Clone, PartialEq, Debug)]
pub struct JobDetail {
    /// Its line, as it reads closed.
    pub row: JobRow,
    /// Why it ended, what to do, what else to know.
    pub words: Vec<Line>,
    pub stage: Stage,
    pub done: u64,
    /// Zero when unknown.
    pub total: u64,
    /// Percent its bar shows while it runs, when known.
    pub share: Option<u8>,
    pub counts: Counts,
    /// Seconds it has run, or took when over.
    pub elapsed: u64,
    /// Seconds left.
    pub left: Option<u64>,
    /// Matches a scan found.
    pub found: u64,
    /// When it ended; empty while running or unknown.
    pub when: String,
}

impl JobDetail {
    /// None where words say why, or a scan's total grows.
    pub(crate) fn has_bar(&self) -> bool {
        match self.stage {
            Stage::Over => !matches!(self.row.tone, Tone::Warn | Tone::Bad),
            Stage::Running => self.counts != Counts::Titles,
            Stage::Waiting | Stage::Asking => true,
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct JobRow {
    /// Tells this job from every other; a tap names it.
    pub id: usize,
    pub kind: Kind,
    /// A path's folders, slash kept; empty for a name alone.
    pub folder: String,
    pub name: String,
    /// Kept whole after the name, such as "1.0.0 → 1.2.0".
    pub version: String,
    /// Right-hand text, such as "41%", "1.9 GB" or "Fail".
    pub note: String,
    pub tone: Tone,
    /// The note tells how it ended, on a pill.
    pub is_over: bool,
    /// Horizontal slide-in offset in pixels, zero at rest.
    pub slide_x: i16,
}

/// A line of the list: a section's heading or job.
#[derive(Clone, PartialEq, Debug)]
pub enum JobLine {
    /// Such as "Active" and how many rows it holds.
    Section {
        name: String,
        count: usize,
    },
    Job(JobRow),
    Open(Box<JobDetail>),
}

impl JobLine {
    /// The job's row, open or closed; none for a heading.
    pub fn job(&self) -> Option<&JobRow> {
        match self {
            JobLine::Job(row) => Some(row),
            JobLine::Open(detail) => Some(&detail.row),
            JobLine::Section { .. } => None,
        }
    }
}

/// Motion state for smooth Activity band transitions; zero at rest.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct JobMotion {
    /// Leading lines belonging to the upper Active/Queued band.
    pub upper_lines: usize,
    /// Visible height of the upper band, in pixels.
    pub upper_shown: i32,
    /// Full height of the upper band, in pixels.
    pub upper_full: i32,
    /// Vertical push offset for Done rows below the heading.
    pub done_push: i32,
    /// Upper band enters or exits from the top edge.
    pub upper_slides_from_top: bool,
    /// Upper lines are sliding away and ignore taps.
    pub is_exiting: bool,
}

impl JobMotion {
    /// Whether any band clip, slide or push is active.
    pub fn is_active(self) -> bool {
        self.upper_lines > 0 || self.upper_shown != self.upper_full || self.done_push != 0 || self.is_exiting
    }
}

/// The part of the list in view, scrolled in pixels.
#[derive(Clone, PartialEq, Debug)]
pub struct JobList {
    /// Shown in place of an empty list.
    pub empty: String,
    /// The lines the view touches, top to bottom.
    pub lines: Vec<JobLine>,
    /// Pixels of the first line above the view.
    pub shift: i32,
    /// Pixels scrolled.
    pub offset: i32,
    /// Pixels every line takes together.
    pub height: i32,
    /// Band motion offsets; default when at rest.
    pub motion: JobMotion,
}

/// What follows once every job ends, as its control shows.
#[derive(Clone, PartialEq, Debug)]
pub struct WhenDone {
    pub value: String,
    /// Drawn in the warning colour.
    pub is_set: bool,
    /// False while no job runs or waits.
    pub is_enabled: bool,
}
