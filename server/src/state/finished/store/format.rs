//! The Done file: a line a row, a checksum last.

use std::fmt::Display;
use std::net::IpAddr;
use std::str::Split;
use std::time::Duration;

use super::super::{FINISHED_KEPT, Finished, FinishedInstall, FinishedJob, JobEnd, SaveNote};
use crate::bytes::ShownIp;
use crate::config::Check;
use crate::failure::{Failure, Fault};
use crate::state::{Job, Kind, Subject, Versions, VersionsOf};
use crate::version::Version;

fn millis_u64(took: Duration) -> u64 {
    u64::try_from(took.as_millis()).unwrap_or(u64::MAX)
}

/// The first line: this word, then the format's number.
pub(super) const MAGIC: &str = "done";
const FORMAT: u32 = 1;
/// The last line: this word, the row count, a checksum.
pub(super) const END: &str = "end";
pub(super) const FIELD: char = '\t';
const INSTALL: &str = "i";
const JOB: &str = "j";
/// A name or path is cut to this many bytes.
pub(super) const TEXT_BYTES_MAX: usize = 1024;
/// The system's words about a failure are cut to this.
pub(super) const DETAIL_BYTES_MAX: usize = 256;

/// `text` cut to `most` bytes at a letter's edge.
fn cut(text: &str, most: usize) -> &str {
    let end = (0..=most.min(text.len())).rev().find(|at| text.is_char_boundary(*at)).unwrap_or(0);
    &text[..end]
}

/// One line being written.
struct Line(String);

impl Line {
    fn new(tag: &str) -> Line {
        Line(tag.to_string())
    }

    /// Adds words cut to `most`, tabs and line ends escaped.
    fn words(mut self, text: &str, most: usize) -> Line {
        self.0.push(FIELD);
        for character in cut(text, most).chars() {
            match character {
                '\\' => self.0.push_str("\\\\"),
                '\t' => self.0.push_str("\\t"),
                '\n' => self.0.push_str("\\n"),
                '\r' => self.0.push_str("\\r"),
                other => self.0.push(other),
            }
        }
        self
    }

    /// Adds a value that holds no tab.
    fn plain<T: Copy + Display>(mut self, value: T) -> Line {
        self.0.push(FIELD);
        self.0.push_str(&value.to_string());
        self
    }

    /// Adds the value, or an empty field.
    fn maybe(self, value: Option<impl Display>) -> Line {
        let text = value.map_or_default(|value| value.to_string());
        self.plain(text.as_str())
    }

    /// Adds a failure's key and what the system said.
    fn fault(self, fault: Option<&Fault>) -> Line {
        let key = fault.map_or("", |fault| fault.failure.key());
        let detail = fault.and_then(|fault| fault.detail.as_deref()).unwrap_or_default();
        self.plain(key).words(detail, DETAIL_BYTES_MAX)
    }
}

/// A subject as its tag and two fields.
fn subject_fields(subject: &Subject) -> (&'static str, String, String) {
    let words = |tag, text: &str| (tag, text.to_string(), String::new());
    match subject {
        Subject::Path(path) => words("path", path),
        Subject::Name(name) => words("name", name),
        Subject::Items(count) => words("items", &count.to_string()),
        Subject::InFolder { folder, count } => ("folder", folder.clone(), count.to_string()),
        Subject::Title(title) => words("title", title),
        Subject::PendingTitles => words("pending", ""),
        Subject::UnusedTickets => words("unused_tickets", ""),
        Subject::UnusedMods => words("unused_mods", ""),
        Subject::SpeedTest => words("speed", ""),
        Subject::Check(check) => words("check", check_word(*check)),
        Subject::UndoSpace => words("undo_space", ""),
        Subject::None => words("none", ""),
    }
}

/// An end as its tag, argument and the system's words.
fn end_fields(end: &JobEnd) -> (&'static str, String, &str) {
    fn faulted<'a>(tag: &'static str, fault: &'a Fault) -> (&'static str, String, &'a str) {
        (tag, fault.failure.key().to_string(), fault.detail.as_deref().unwrap_or_default())
    }
    match end {
        JobEnd::Done => ("done", String::new(), ""),
        JobEnd::Cancelled => ("cancelled", String::new(), ""),
        JobEnd::Newer(version) => ("newer", version.clone(), ""),
        JobEnd::Ready => ("ready", String::new(), ""),
        JobEnd::Dropped(fault) => faulted("dropped", fault),
        JobEnd::Failed(fault) => faulted("failed", fault),
        JobEnd::Warned(fault) => faulted("warned", fault),
    }
}

#[optimize(size)]
pub(super) fn install_line(install: &FinishedInstall) -> String {
    let Versions { from, to, of } = install.versions;
    let line = Line::new(INSTALL)
        .words(&install.name, TEXT_BYTES_MAX)
        .maybe(from)
        .maybe(to)
        .plain(install.size)
        .plain(millis_u64(install.took))
        .maybe(install.peer.map(ShownIp))
        .fault(install.failure.as_ref())
        .fault(install.warning.as_ref())
        .maybe(install.dsiware)
        .maybe(install.ended_at)
        .plain(u8::from(install.needs_seed));
    let ends_with_save = of == VersionsOf::Title && !install.is_old_gone;
    if install.save == SaveNote::None && install.save_backup.is_none() && ends_with_save {
        return line.0;
    }
    let backup = install.save_backup.as_deref().unwrap_or_default();
    let line = line.plain(install.save.as_str()).words(backup, TEXT_BYTES_MAX);
    if ends_with_save {
        return line.0;
    }
    let line = line.plain(of.as_str());
    if install.is_old_gone { line.plain(1).0 } else { line.0 }
}

#[optimize(size)]
fn job_line(ended: &FinishedJob) -> String {
    let (tag, first, second) = subject_fields(&ended.job.subject);
    let (end, argument, detail) = end_fields(&ended.end);
    Line::new(JOB)
        .plain(ended.job.kind.as_str())
        .plain(tag)
        .words(&first, TEXT_BYTES_MAX)
        .words(&second, TEXT_BYTES_MAX)
        .plain(ended.done)
        .plain(ended.total)
        .plain(ended.found)
        .plain(ended.skipped)
        .plain(millis_u64(ended.took))
        .maybe(ended.undo)
        .maybe(ended.peer.map(ShownIp))
        .plain(end)
        .words(&argument, TEXT_BYTES_MAX)
        .words(detail, DETAIL_BYTES_MAX)
        .plain(u8::from(ended.counts_items))
        .maybe(ended.ended_at)
        .0
}

/// The rows as the file holds them.
#[optimize(size)]
pub(super) fn encode(rows: &[Finished]) -> String {
    let line = |row: &Finished| match row {
        Finished::Install(install) => install_line(install),
        Finished::Job(ended) => job_line(ended),
    };
    let body: String = rows.iter().map(|row| line(row) + "\n").collect();
    let text = format!("{MAGIC}{FIELD}{FORMAT}\n{body}");
    let sum = crc32fast::hash(text.as_bytes());
    format!("{text}{END}{FIELD}{}{FIELD}{sum:08x}\n", rows.len())
}

/// A line's fields; a bad one marks the row bad.
struct Fields<'a> {
    split: Split<'a, char>,
    is_bad: bool,
}

impl<'a> Fields<'a> {
    fn new(line: &'a str) -> Fields<'a> {
        Fields { split: line.split(FIELD), is_bad: false }
    }

    fn raw(&mut self) -> &'a str {
        let field = self.split.next();
        self.is_bad |= field.is_none();
        field.unwrap_or_default()
    }

    fn words(&mut self) -> String {
        let raw = self.raw();
        unescape(raw, &mut self.is_bad)
    }

    fn number<T: std::str::FromStr + Default>(&mut self) -> T {
        let read = self.raw().parse().ok();
        self.is_bad |= read.is_none();
        read.unwrap_or_default()
    }

    fn millis(&mut self) -> Duration {
        Duration::from_millis(self.number())
    }

    /// Empty is none; what `read` refuses marks the row bad.
    fn maybe<T>(&mut self, read: impl FnOnce(&str) -> Option<T>) -> Option<T> {
        match self.raw() {
            "" => None,
            text => {
                let value = read(text);
                self.is_bad |= value.is_none();
                value
            }
        }
    }

    fn version(&mut self) -> Option<Version> {
        self.maybe(Version::parse)
    }

    fn peer(&mut self) -> Option<IpAddr> {
        self.maybe(|text| text.parse().ok())
    }

    /// A flag older rows lack; it reads as unset.
    fn flag(&mut self) -> bool {
        self.split.next() == Some("1")
    }

    /// A number older rows lack; it reads as none.
    fn later_number<T: std::str::FromStr>(&mut self) -> Option<T> {
        self.split.next().and_then(|text| text.parse().ok())
    }

    /// A save note older rows lack; it reads as none.
    fn later_save(&mut self) -> SaveNote {
        self.split.next().map_or(SaveNote::None, SaveNote::parse)
    }

    /// What the versions are of; older rows lack it.
    fn later_of(&mut self) -> VersionsOf {
        self.split.next().map_or(VersionsOf::Title, VersionsOf::parse)
    }

    /// Escaped text older rows lack; empty reads as none.
    fn later_words(&mut self) -> Option<String> {
        let raw = self.split.next()?;
        Some(unescape(raw, &mut self.is_bad)).filter(|text| !text.is_empty())
    }

    /// A failure's key, then its words; no key is none.
    fn fault(&mut self) -> Option<Fault> {
        let (key, detail) = (self.raw(), self.words());
        Some(key).filter(|key| !key.is_empty()).map(|key| fault_of(key, detail))
    }
}

/// Unescapes tab, newline, return and backslash in a field.
#[optimize(size)]
fn unescape(raw: &str, is_bad: &mut bool) -> String {
    let mut text = String::new();
    let mut characters = raw.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            text.push(character);
            continue;
        }
        match characters.next() {
            Some('t') => text.push('\t'),
            Some('n') => text.push('\n'),
            Some('r') => text.push('\r'),
            Some(other) => text.push(other),
            None => *is_bad = true,
        }
    }
    text
}

/// The failure `key` names, else the general one.
fn fault_of(key: &str, detail: String) -> Fault {
    let failure = Failure::of_key(key).unwrap_or(Failure::Failed);
    Fault { failure, detail: Some(detail).filter(|detail| !detail.is_empty()) }
}

/// The subject; none for a tag not known.
fn subject(fields: &mut Fields<'_>) -> Option<Subject> {
    let tag = fields.raw();
    let (first, second) = (fields.words(), fields.words());
    Some(match tag {
        "path" => Subject::Path(first),
        "name" => Subject::Name(first),
        "items" => Subject::Items(first.parse().ok()?),
        "folder" => Subject::InFolder { folder: first, count: second.parse().ok()? },
        "title" => Subject::Title(first),
        "pending" => Subject::PendingTitles,
        "unused_tickets" => Subject::UnusedTickets,
        "unused_mods" => Subject::UnusedMods,
        "speed" => Subject::SpeedTest,
        "check" => Subject::Check(Check::ALL.into_iter().find(|check| check_word(*check) == first)?),
        "undo_space" => Subject::UndoSpace,
        "none" => Subject::None,
        _ => return None,
    })
}

fn check_word(check: Check) -> &'static str {
    match check {
        Check::App => "app",
        Check::List => "list",
        Check::Games => "games",
    }
}

/// The end; none for a tag not known.
fn end(fields: &mut Fields<'_>) -> Option<JobEnd> {
    let tag = fields.raw();
    let (argument, detail) = (fields.words(), fields.words());
    Some(match tag {
        "done" => JobEnd::Done,
        "cancelled" => JobEnd::Cancelled,
        "newer" => JobEnd::Newer(argument),
        "ready" => JobEnd::Ready,
        "dropped" => JobEnd::Dropped(fault_of(&argument, detail)),
        "failed" => JobEnd::Failed(fault_of(&argument, detail)),
        "warned" => JobEnd::Warned(fault_of(&argument, detail)),
        _ => return None,
    })
}

#[optimize(size)]
fn install_row(mut fields: Fields<'_>) -> Option<Finished> {
    let name = fields.words();
    let (from, to) = (fields.version(), fields.version());
    let (size, took, peer) = (fields.number(), fields.millis(), fields.peer());
    let (failure, warning) = (fields.fault(), fields.fault());
    let (dsiware, ended_at, needs_seed) = (fields.later_number(), fields.later_number(), fields.flag());
    let (save, save_backup) = (fields.later_save(), fields.later_words());
    let versions = Versions { from, to, of: fields.later_of() };
    let install = FinishedInstall {
        name,
        versions,
        size,
        failure,
        warning,
        took,
        peer,
        dsiware,
        ended_at,
        needs_seed,
        save,
        save_backup,
        is_old_gone: fields.flag(),
    };
    (!fields.is_bad).then_some(Finished::Install(install))
}

#[optimize(size)]
fn job_row(mut fields: Fields<'_>) -> Option<Finished> {
    let kind = Kind::of(fields.raw())?;
    let job = Job::new(kind, subject(&mut fields)?);
    let (done, total, found, skipped) = (fields.number(), fields.number(), fields.number(), fields.number());
    let (took, undo, peer) = (fields.millis(), fields.maybe(|text| text.parse().ok()), fields.peer());
    let end = end(&mut fields)?;
    let (counts_items, ended_at) = (fields.flag(), fields.later_number());
    let ended = FinishedJob {
        job,
        done,
        total,
        counts_items,
        found,
        skipped,
        end,
        took,
        undo,
        peer,
        ended_at,
        seq: 0,
        moved: Vec::new(),
        deleted: Vec::new(),
    };
    (!fields.is_bad).then_some(Finished::Job(ended))
}

/// A row; none when unknown or unreadable.
pub(super) fn row(line: &str) -> Option<Finished> {
    let mut fields = Fields::new(line);
    match fields.raw() {
        INSTALL => install_row(fields),
        JOB => job_row(fields),
        _ => None,
    }
}

/// The newest rows of a file; none if damaged.
#[optimize(size)]
pub(super) fn decode(bytes: &[u8]) -> Option<Vec<Finished>> {
    let text = std::str::from_utf8(bytes).ok()?;
    let (body, last) = text.split_at(text.strip_suffix('\n')?.rfind('\n')? + 1);
    let mut tail = last.trim_end().split(FIELD);
    (tail.next()? == END).then_some(())?;
    let count: usize = tail.next()?.parse().ok()?;
    let sum = u32::from_str_radix(tail.next()?, 16).ok()?;
    (crc32fast::hash(body.as_bytes()) == sum).then_some(())?;
    let mut lines = body.lines();
    let mut head = lines.next()?.split(FIELD);
    let is_known = head.next()? == MAGIC && head.next()?.parse::<u32>().ok()? <= FORMAT;
    let lines: Vec<&str> = lines.collect();
    (is_known && lines.len() == count).then_some(())?;
    let rows: Vec<Finished> = lines.into_iter().filter_map(row).collect();
    let excess = rows.len().saturating_sub(FINISHED_KEPT);
    Some(rows.into_iter().skip(excess).collect())
}
