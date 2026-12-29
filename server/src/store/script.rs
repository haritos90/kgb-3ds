//! Download scripts, checked whole before any is offered.

use std::collections::HashSet;

use super::note::{Origin, folded};
use super::pattern::Pattern;
use super::place::{self, Output};
use super::words::{Shape, named};
use crate::failure::{Failure, Fault};
use crate::file_type::Format;
use crate::install::link::Address;
use crate::paths;

mod answers;
mod moves;

pub use answers::Question;

/// The most steps one script takes.
pub const MOST_STEPS: usize = 64;
/// What a package's name ends in.
const PACKAGE: &str = "cia";
/// The longest link to a download, in bytes.
pub const MOST_LINK_BYTES: usize = 1024;
/// The longest question, in bytes.
const MOST_QUESTION_BYTES: usize = 512;
/// The longest name an answer is kept under, in bytes.
const MOST_ANSWER_BYTES: usize = 64;
/// GitHub's longest account and project names, and a slash.
const MOST_PROJECT_BYTES: usize = 39 + 1 + 100;

/// One thing a script does, its fields checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Download {
        link: String,
        to: String,
    },
    /// Downloads a file of a project's newest release.
    Release {
        /// `name/project` on GitHub.
        project: String,
        file: Pattern,
        to: String,
        takes_prereleases: bool,
    },
    Extract {
        archive: String,
        members: Pattern,
        to: Output,
    },
    Install {
        package: String,
    },
    Delete {
        path: String,
    },
    Move {
        from: String,
        to: String,
    },
    MakeFolder {
        path: String,
    },
    /// Asks first, then removes a folder and all inside.
    RemoveFolder {
        path: String,
    },
    Ask {
        question: String,
        /// Steps a No passes over; zero ends the script.
        passes: usize,
        /// What the store calls the answer.
        name: Option<String>,
    },
    Skip {
        steps: usize,
    },
}

/// The value after `name`; `fields` alternates names and values.
pub(super) fn field<'a>(fields: &'a [String], name: &str) -> Option<&'a str> {
    let (pairs, _) = fields.as_chunks::<2>();
    pairs.iter().find(|[known, _]| known == name).map(|[_, value]| value.as_str())
}

/// The fields of one step, by name.
struct Fields<'a> {
    kind: &'a str,
    fields: &'a [String],
}

impl<'a> Fields<'a> {
    fn find(&self, name: &str) -> Option<&'a str> {
        field(self.fields, name)
    }

    /// A step without `name` cannot run.
    fn need(&self, name: &str) -> Result<&'a str, Fault> {
        self.find(name).ok_or_else(|| self.refused(name))
    }

    fn count(&self, name: &str) -> Result<usize, Fault> {
        let text = self.need(name)?;
        let is_plain = text.bytes().all(|byte| byte.is_ascii_digit());
        text.parse().ok().filter(|_| is_plain).ok_or_else(|| self.refused(name))
    }

    fn flag(&self, name: &str) -> Result<bool, Fault> {
        match self.find(name) {
            None | Some("false") => Ok(false),
            Some("true") => Ok(true),
            Some(_) => Err(self.refused(name)),
        }
    }

    /// The store's words, none of them hidden.
    fn text(&self, name: &str, shape: Shape, most: usize) -> Result<String, Fault> {
        shape.read(self.need(name)?, most).filter(|text| !text.is_empty()).ok_or_else(|| self.refused(name))
    }

    #[optimize(size)]
    fn pattern(&self, name: &str) -> Result<Pattern, Fault> {
        let text = self.need(name)?;
        Pattern::parse(text).ok_or_else(|| Fault { failure: Failure::ScriptPattern, detail: Some(named(text)) })
    }

    fn refused(&self, name: &str) -> Fault {
        unsupported(&format!("{} {name}", self.kind))
    }
}

fn unsupported(what: &str) -> Fault {
    Fault { failure: Failure::ScriptStep, detail: Some(named(what)) }
}

/// `text`, if it is an encrypted link without credentials.
pub(super) fn link(text: &str) -> Result<String, Fault> {
    if text.len() > MOST_LINK_BYTES {
        return Err(Failure::LinkTooLong.into());
    }
    let address = Address::parse(text)?;
    if address.is_secure {
        Ok(text.into())
    } else {
        Err(Fault { failure: Failure::NotEncrypted, detail: Some(named(&address.host)) })
    }
}

/// The format `archive`'s name promises; a RAR is refused.
pub fn format(archive: &str) -> Result<Option<Format>, Fault> {
    // Its unpacker cannot stop at the size a member states.
    match Format::of(archive) {
        Some(Format::Rar) => Err(Fault { failure: Failure::ScriptRar, detail: Some(named(archive)) }),
        format => Ok(format),
    }
}

/// Whether `text` is `name/project`, as GitHub writes them.
fn is_project(text: &str) -> bool {
    let is_name = |part: &str| {
        !part.is_empty()
            && !part.bytes().all(|byte| byte == b'.')
            && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    };
    text.len() <= MOST_PROJECT_BYTES
        && text.split_once('/').is_some_and(|(name, project)| is_name(name) && is_name(project))
}

impl Step {
    /// Reads a step of `kind`; `fields` alternates names and values.
    #[optimize(size)]
    pub fn parse(kind: &str, fields: &[String]) -> Result<Step, Fault> {
        let fields = Fields { kind, fields };
        let path = |name: &str| place::file(fields.need(name)?);
        Ok(match kind {
            "downloadFile" => Step::Download { link: link(fields.need("file")?)?, to: path("output")? },
            "downloadRelease" => Step::Release {
                project: Some(fields.need("repo")?)
                    .filter(|project| is_project(project))
                    .map(Into::into)
                    .ok_or_else(|| fields.refused("repo"))?,
                file: fields.pattern("file")?,
                to: path("output")?,
                takes_prereleases: fields.flag("includePrereleases")?,
            },
            "extractFile" => Step::Extract {
                archive: path("file").and_then(|archive| format(&archive).map(|_| archive))?,
                members: fields.pattern("input")?,
                to: Output::parse(fields.need("output")?)?,
            },
            "installCia" => Step::Install { package: path("file")? },
            "deleteFile" => Step::Delete { path: path("file")? },
            "move" => Step::Move { from: path("old")?, to: path("new")? },
            "mkdir" => Step::MakeFolder { path: place::new_folder(fields.need("directory")?)? },
            "rmdir" => Step::RemoveFolder { path: place::folder(fields.need("directory")?)? },
            "promptMessage" => Step::Ask {
                question: fields.text("message", Shape::Lines, MOST_QUESTION_BYTES)?,
                passes: fields.count("count")?,
                name: fields.find("name").map(|_| fields.text("name", Shape::Line, MOST_ANSWER_BYTES)).transpose()?,
            },
            "skip" => Step::Skip { steps: fields.count("count")? },
            _ => return Err(unsupported(kind)),
        })
    }

    /// The paths it changes, as far as known.
    fn changes(&self) -> Vec<&str> {
        match self {
            Step::Download { to, .. } | Step::Release { to, .. } => vec![to],
            Step::Extract { to, .. } => vec![to.start()],
            Step::Delete { path } | Step::MakeFolder { path } | Step::RemoveFolder { path } => vec![path],
            Step::Move { from, to } => vec![from, to],
            Step::Install { .. } | Step::Ask { .. } | Step::Skip { .. } => Vec::new(),
        }
    }

    /// The one file it reads.
    fn reads(&self) -> Option<&str> {
        match self {
            Step::Extract { archive, .. } => Some(archive),
            Step::Install { package } => Some(package),
            _ => None,
        }
    }

    /// Every path its text names.
    fn names(&self) -> Vec<&str> {
        self.changes().into_iter().chain(self.reads()).collect()
    }

    fn effect(&self) -> Option<Effect<'_>> {
        match self {
            Step::Download { to, .. } | Step::Release { to, .. } => Some(Effect::Covers(to)),
            Step::Extract { to, .. } => Some(Effect::Fills(if to.start().is_empty() { "/" } else { to.start() })),
            Step::Delete { path } => Some(Effect::Deletes(path)),
            Step::Move { from, to } => Some(Effect::Moves { from, to }),
            Step::RemoveFolder { path } => Some(Effect::Removes(path)),
            Step::Install { .. } | Step::MakeFolder { .. } | Step::Ask { .. } | Step::Skip { .. } => None,
        }
    }

    /// The one file it makes, if it makes just one.
    pub fn makes(&self) -> Option<&str> {
        match self {
            Step::Download { to, .. } | Step::Release { to, .. } => Some(to),
            // One exact member may get its own path.
            Step::Extract { to, .. } => Some(to.start()).filter(|path| !path.is_empty()),
            _ => None,
        }
    }
}

/// What a step does to files already there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Effect<'a> {
    /// Puts one file there, over an old one.
    Covers(&'a str),
    /// Unpacks an archive there, over old files inside.
    Fills(&'a str),
    Deletes(&'a str),
    /// Moves a file or a folder, over an old file.
    Moves {
        from: &'a str,
        to: &'a str,
    },
    /// Removes a folder with all inside.
    Removes(&'a str),
}

/// Whether `path` is named as a package or an archive.
fn is_packed(path: &str) -> bool {
    paths::has_extension(path, &[PACKAGE]) || format(path).is_ok_and(|format| format.is_some())
}

/// Whether `step` deletes `path`.
fn deletes(step: &Step, path: &str) -> bool {
    matches!(step, Step::Delete { path: gone } if paths::is_same(gone, path))
}

/// What a script did to one path so far.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Touched {
    Never,
    /// Unpacked into: one file if read as one.
    Filled,
    Made,
    /// Made, then deleted, and nothing else.
    Scratch,
    Otherwise,
}

impl Touched {
    const ALL: [Touched; 5] = [Touched::Never, Touched::Filled, Touched::Made, Touched::Scratch, Touched::Otherwise];

    /// Its place in a set of several.
    fn bit(self) -> u8 {
        1 << self as u8
    }

    /// What `path` is after `step`; `is_file` unless a folder.
    fn after(self, step: &Step, path: &str, is_file: bool) -> Touched {
        let is_read = is_file && step.reads().is_some_and(|read| paths::is_same(read, path));
        let now = if self == Touched::Filled && is_read { Touched::Made } else { self };
        if !step.changes().iter().any(|own| paths::is_same(own, path)) {
            return now;
        }
        match (now, step) {
            (Touched::Never, Step::Extract { .. }) => Touched::Filled,
            (Touched::Never, _) if step.makes().is_some() => Touched::Made,
            (Touched::Made, Step::Delete { .. }) => Touched::Scratch,
            _ => Touched::Otherwise,
        }
    }
}

/// The steps of a script this console runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// Folders on the card, folded, named like one file.
    pub folders: HashSet<String>,
}

impl Plan {
    /// Whether a step from `next` on deletes `path`.
    pub fn is_deleted_after(&self, next: usize, path: &str) -> bool {
        self.steps.iter().skip(next).any(|step| deletes(step, path))
    }

    /// The plan for a card whose folders `is_folder` tells.
    pub fn on_card(mut self, is_folder: impl Fn(&str) -> bool) -> Plan {
        let filled = self.steps.iter().filter(|step| matches!(step, Step::Extract { .. })).filter_map(Step::makes);
        self.folders = filled.filter(|path| is_packed(path) && is_folder(path)).map(folded).collect();
        self
    }

    /// Refuses what no script of `from` may name.
    #[optimize(size)]
    pub fn check(&self, from: &Origin) -> Result<(), Fault> {
        let mut names = self.steps.iter().flat_map(Step::names);
        names.find_map(|path| place::refusal(path, from.is_signed())).map_or(Ok(()), Err)
    }

    /// The steps that may follow `at`, the end included.
    fn follows(&self, at: usize) -> [usize; 2] {
        let (next, end) = (at + 1, self.steps.len());
        let past = |passed: usize| next.saturating_add(passed).min(end);
        match self.steps[at] {
            Step::Ask { passes: 0, .. } => [next, end],
            Step::Ask { passes, .. } => [next, past(passes)],
            Step::Skip { steps } => [past(steps); 2],
            _ => [next; 2],
        }
    }

    /// Whether each run touching `path` makes, then deletes it.
    #[optimize(size)]
    fn is_scratch(&self, path: &str) -> bool {
        let is_file = is_packed(path) && !self.folders.contains(&folded(path));
        // What `path` may be before each step, whatever the answers.
        let mut before = vec![0u8; self.steps.len() + 1];
        before[0] = Touched::Never.bit();
        for (at, step) in self.steps.iter().enumerate() {
            let known = Touched::ALL.into_iter().filter(|touched| before[at] & touched.bit() != 0);
            let after = known.fold(0, |all, touched| all | touched.after(step, path, is_file).bit());
            for next in self.follows(at) {
                before[next] |= after;
            }
        }
        before[self.steps.len()] & !Touched::Never.bit() == Touched::Scratch.bit()
    }

    /// Folded paths that every run makes and deletes again.
    #[optimize(size)]
    fn scratches(&self) -> HashSet<String> {
        let mut paths = self.deleted_from(0);
        paths.retain(|path| self.is_scratch(path));
        paths
    }

    /// Paths, folded, that steps from `next` on delete.
    pub fn deleted_from(&self, next: usize) -> HashSet<String> {
        let steps = self.steps.iter().skip(next);
        steps.filter_map(|step| if let Step::Delete { path } = step { Some(folded(path)) } else { None }).collect()
    }

    /// Card paths its steps from `next` on name to change.
    #[optimize(size)]
    pub fn named_from(&self, next: usize) -> Vec<&str> {
        let is_made = |before: usize, path: &str| {
            self.steps[..before].iter().any(|step| step.makes().is_some_and(|made| paths::is_same(made, path)))
        };
        let mut out = Vec::new();
        for (at, step) in self.steps.iter().enumerate().skip(next) {
            match step {
                Step::Download { to, .. } | Step::Release { to, .. } if !self.is_deleted_after(at + 1, to) => {
                    out.push(to.as_str());
                }
                Step::Delete { path } if !is_made(at, path) => out.push(path.as_str()),
                Step::Move { from, to } => out.extend([from.as_str(), to.as_str()]),
                Step::RemoveFolder { path } => out.push(path.as_str()),
                _ => {}
            }
        }
        out
    }

    /// What its text alone tells it does to old files.
    #[optimize(size)]
    pub fn effects(&self) -> Vec<Effect<'_>> {
        let scratches = self.scratches();
        let is_scratch = |effect: &Effect<'_>| match effect {
            Effect::Covers(path) | Effect::Fills(path) | Effect::Deletes(path) => scratches.contains(&folded(path)),
            Effect::Moves { .. } | Effect::Removes(_) => false,
        };
        let mut out = Vec::new();
        for effect in self.steps.iter().filter_map(Step::effect) {
            if !is_scratch(&effect) && !out.contains(&effect) {
                out.push(effect);
            }
        }
        out
    }

    /// Whether a step puts one file at `path`, by name.
    pub fn places(&self, path: &str) -> bool {
        self.effects().iter().any(|effect| match effect {
            Effect::Covers(to) | Effect::Fills(to) | Effect::Moves { to, .. } => paths::is_same(to, path),
            Effect::Deletes(_) | Effect::Removes(_) => false,
        })
    }

    /// Start-up and system paths it changes, named before it runs.
    #[optimize(size)]
    pub fn guarded(&self) -> Vec<&str> {
        let (scratches, mut seen, mut out) = (self.scratches(), HashSet::new(), Vec::new());
        for step in &self.steps {
            for path in step.changes() {
                if place::is_guarded(path) {
                    let key = folded(path);
                    if !scratches.contains(&key) && seen.insert(key) {
                        out.push(path);
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests;
