//! The prompts the Files tab raises.

use server::archive::{Contents, Refusal};
use server::failure::{Failure, Fault};
use server::files::Weight;
use server::loader::{Flaw, Unfit};
use server::paths;
use server::retroarch::{Core, System};
use server::storage::Unpack;
use server::text::edit::{EDIT_CAP_BYTES, NotOpened, Refusal as EditRefusal};
use server::titles::dsiware;
use server::undo::{self, Item};
use ui::Label;
use ui::model::{Choice, Command, Key, Line, Prompt, Tone};
use ui::picture::PictureError;
use ui::screens::{self, NameRoom};

use super::card::CardAction;
use super::counting::SaveHint;
use super::kinds;
use super::panel::fact;
use super::weighing::Weighing;

use crate::language;
use crate::nav::ctx::UndoRoom;

const MEBIBYTE: u64 = 1 << 20;

/// Why an item cannot be acted on; one button.
pub enum Blocked {
    Repack(Refusal),
    Picture(PictureError),
    /// The card would not give the file.
    Unreadable,
    /// The file is no Luma3DS crash dump.
    NotCrashDump,
    /// Why the archive cannot be read.
    Archive(Fault),
    /// Why a cartridge image does not convert.
    Image(Failure),
    /// Why the card's game cannot be used for the action.
    Card(CardAction, Failure),
    /// Why a typed folder is refused.
    Folder(Failure),
    /// Why the installer refused a package.
    Install(Failure),
    /// Why a `.3dsx` cannot be launched.
    Launch(Unfit),
    /// No core of the system is installed; this one fits.
    Core(System, Option<Core>),
    /// The system's installed cores take no file of this ending.
    Ending(System, &'static str, Option<Core>),
    /// The explicit emulator or core override is not installed.
    Target(String),
    /// Why the camera read no code.
    Scan(Failure),
    /// Why a text file is not opened for editing.
    Edit(NotOpened),
    /// The jobs that a test crash could cut short.
    Crash {
        running: String,
    },
}

/// A delete's items and the room, until weighed.
pub struct Unweighed {
    pub weighing: Weighing,
    pub items: Vec<Item>,
    pub room: UndoRoom,
}

impl Unweighed {
    /// Their weight, and what Undo then does with them.
    pub fn found(&self) -> Option<(Weight, Undone)> {
        let weight = self.weighing.weight()?;
        Some((weight, Undone::of(self.room, self.items.clone(), Some(weight))))
    }
}

/// What Undo does with the items of a delete.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Undone {
    /// The undo space is off.
    Off,
    All,
    /// This many go forever; the others come back.
    AllBut(usize),
    Nothing,
}

impl Undone {
    /// For items that fit the space whole or not.
    pub fn whole(room: UndoRoom, is_fitting: bool) -> Undone {
        match room.limit {
            0 => Undone::Off,
            _ if is_fitting && !room.is_full => Undone::All,
            _ => Undone::Nothing,
        }
    }

    /// For `items`, some not covered; until weighed, the worst.
    pub fn of(room: UndoRoom, items: Vec<Item>, weight: Option<Weight>) -> Undone {
        let limit = room.limit;
        let (kept, lost): (Vec<Item>, Vec<Item>) = items.into_iter().partition(|item| undo::covers(&item.path));
        if limit > 0 && kept.is_empty() {
            return Undone::Nothing;
        }
        let known = Undone::whole(room, undo::would_keep(limit, &kept));
        if known != Undone::All {
            return known;
        }
        let is_weighed = weight.is_some_and(|weight| weight.bytes <= limit);
        if !is_weighed && kept.iter().any(|item| item.is_folder) {
            return Undone::Nothing;
        }
        if lost.is_empty() { Undone::All } else { Undone::AllBut(lost.len()) }
    }

    /// The question said that everything comes back.
    pub fn is_promised(self) -> bool {
        self == Undone::All
    }

    /// Whether the bytes leave the card.
    pub fn frees(self) -> bool {
        matches!(self, Undone::Off | Undone::Nothing)
    }

    /// What the question says of its `count` items.
    pub fn line(self, count: usize) -> Option<Line> {
        let (label, count, tone) = match self {
            Undone::Off => return None,
            Undone::All => (Label::PromptModsUndo, count, Tone::Muted),
            Undone::AllBut(lost) => (Label::PromptSomeForever, lost, Tone::Warn),
            Undone::Nothing => (Label::PromptModsForever, count, Tone::Warn),
        };
        Some(Line::new(language::counted(label, count), tone))
    }
}

pub(super) fn tick(label: Label, value: String, is_on: bool) -> Choice {
    Choice { label: language::string(label), value, tone: Tone::Plain, is_on, is_enabled: true, key: None }
}

/// A prompt without facts, ticks or confirm button.
pub(in crate::nav) fn base(title: &str, name: &str, lines: Vec<Line>) -> Prompt {
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: title.into(),
        name: name.into(),
        lines,
        cancel: Command::new(Key::B, language::string(Label::ButtonCancel)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: None,
        is_dangerous: false,
        hint: String::new(),
    }
}

/// Whole mebibytes, such as "64 MB".
fn rounded(bytes: u64) -> String {
    if bytes.is_multiple_of(MEBIBYTE) {
        language::fill(Label::SizeMegabytes, &[&language::count(bytes / MEBIBYTE)])
    } else {
        language::size(bytes)
    }
}

/// The line for packages that need a seed, of `chosen`.
fn seed_line(seeded: usize, chosen: usize) -> Option<Line> {
    let text = match seeded {
        0 => return None,
        _ if chosen == 1 => language::string(Label::PromptNeedsSeed),
        many => language::counted(Label::PromptNeedsSeedMany, many),
    };
    Some(Line::new(text, Tone::Warn))
}

/// The line describing how save data is handled on reinstall.
fn save_line(save: SaveHint) -> Option<Line> {
    let label = match save {
        SaveHint::None => return None,
        SaveHint::Kept => Label::PromptSaveKept,
        SaveHint::ReinstallKept => Label::PromptReinstallSaveKept,
        SaveHint::BackedUp => Label::PromptSaveBackedUp,
        SaveHint::ReinstallBackedUp => Label::PromptReinstallSaveBackedUp,
    };
    Some(Line::new(language::string(label), Tone::Plain))
}

/// The tick flips with SELECT or a tap; A installs.
pub fn install(
    paths: &[String],
    deletes_source: bool,
    (charge, older, seeded): (Option<u8>, Option<&str>, usize),
    skipped: &[String],
    dsiware: Option<dsiware::Count>,
    save: SaveHint,
) -> Prompt {
    let names: Vec<&str> = paths.iter().map(|path| paths::name(path)).collect();
    let title = match (names.len(), older.is_some()) {
        (1, false) => language::string(Label::PromptInstallOne),
        (1, true) => language::string(Label::PromptInstallOneOlder),
        (many, false) => language::counted(Label::PromptInstallMany, many),
        (many, true) => language::fill(Label::PromptInstallManyOlder, &[&language::count(many as u64)]),
    };
    let battery =
        charge.map(|charge| Line::new(language::fill(Label::PromptBattery, &[&charge.to_string()]), Tone::Warn));
    let left = match skipped {
        [] => None,
        [one] => Some(kinds::naming(Label::PromptSkippedOne, one)),
        many => Some(language::counted(Label::PromptSkippedMany, many.len())),
    };
    let older_line = older.map(|line| Line::new(line.to_string(), Tone::Plain));
    let save = save_line(save);
    let warning = dsiware
        .filter(|count| count.needs_warning())
        .map(|_| Line::new(language::string(Label::PromptDsiwareLimit), Tone::Warn));
    let seed = seed_line(seeded, names.len());
    let left = left.map(|line| Line::new(line, Tone::Muted));
    let mut lines = Vec::new();
    for item in [older_line, save, warning, seed, battery, left].into_iter().flatten() {
        lines.push(item);
    }
    let facts = dsiware
        .map(|count| {
            let now = language::count(count.now as u64);
            let limit = language::count(dsiware::HOME_MENU_LIMIT as u64);
            fact(Label::TitleTypeDsiware, language::fill(Label::AmountOf, &[&now, &limit]), Tone::Plain)
        })
        .into_iter()
        .collect();
    let confirm = if older.is_some() { Label::ButtonInstallOlder } else { Label::ButtonInstall };
    Prompt {
        title_warning: older.map(|_| language::string(Label::PromptWithDowngrade)),
        facts,
        choices: vec![tick(Label::PromptDeleteAfterInstall, String::new(), deletes_source)],
        alternative: Some(Command::new(Key::Select, language::string(Label::ButtonSelect))),
        confirm: Some(Command::new(Key::A, language::string(confirm))),
        ..base(&title, &screens::listed_files(&names, language::locale()), lines)
    }
}

/// The ticks pick the folder and whether the archive stays.
pub fn extract(path: &str, contents: Option<Contents>, free: Option<u64>, how: Unpack) -> Prompt {
    let found = |contents: Contents| {
        let files = kinds::files(contents.files);
        [
            fact(Label::FactContains, files, Tone::Plain),
            fact(Label::FactUnpacked, language::size(contents.bytes), Tone::Plain),
        ]
    };
    let room = free.map(|free| fact(Label::FactFreeAfter, language::size(free), Tone::Plain));
    let folder = paths::name(&Unpack::target(path)).to_string();
    let choices = vec![
        tick(Label::PromptIntoFolder, folder, how.is_into_folder),
        tick(Label::PromptDeleteArchive, String::new(), how.deletes_after),
    ];
    let mut facts = Vec::new();
    if let Some(contents) = contents {
        facts.extend(found(contents));
    }
    facts.extend(room);
    Prompt {
        facts,
        choices,
        alternative: Some(Command::new(Key::Select, language::string(Label::ButtonSelect))),
        confirm: Some(Command::new(Key::A, language::string(Label::ButtonExtract))),
        ..base(
            language::text(Label::PromptExtractTitle),
            &screens::file_name(paths::name(path), NameRoom::Heading),
            Vec::new(),
        )
    }
}

/// Before any long job: Y in background, X on screen.
fn long(name: &str, size: String) -> Prompt {
    Prompt {
        subtitle: language::string(Label::PromptLongSubtitle),
        alternative: Some(Command::new(Key::X, language::string(Label::ButtonWait))),
        confirm: Some(Command::new(Key::Y, language::string(Label::ButtonYes))),
        ..base(language::text(Label::PromptLongTitle), name, vec![Line::new(size, Tone::Muted)])
    }
}

/// The long-job prompt for a delete.
pub fn delete_long(paths: &[String], weight: Weight, undone: Undone) -> Prompt {
    let names: Vec<&str> = paths.iter().map(|path| paths::name(path)).collect();
    let size = match weight.bytes {
        bytes if bytes > 0 && undone.frees() => language::fill(Label::PromptFrees, &[&language::size(bytes)]),
        _ => kinds::items(weight.items),
    };
    let mut prompt = long(&screens::listed_files(&names, language::locale()), size);
    prompt.lines.extend(undone.line(paths.len()));
    prompt
}

/// A folder by A, a file by X; named next.
pub fn new_item(folder: &str) -> Prompt {
    Prompt {
        alternative: Some(Command::new(Key::X, language::string(Label::ButtonFile))),
        confirm: Some(Command::new(Key::A, language::string(Label::ButtonFolder))),
        ..base(language::text(Label::PromptNewTitle), "", vec![Line::new(folder.to_string(), Tone::Muted)])
    }
}

/// The cause of `failure` and the way out.
fn failed(failure: Failure) -> Vec<Line> {
    let cause = Line::new(language::cause(&failure.into()), Tone::Plain);
    vec![cause, Line::new(language::advice(failure), Tone::Muted)]
}

/// Why an image does not convert; how to decrypt one.
fn image_lines(failure: Failure) -> Vec<Line> {
    let mut lines = failed(failure);
    if failure == Failure::ImageEncrypted {
        lines.push(Line::new(language::string(Label::PromptDecryptSteps), Tone::Muted));
    }
    lines
}

/// A broken `.3dsx`, then the check it failed.
fn broken_lines(flaw: Flaw) -> Vec<Line> {
    let words = language::string(flaw.words());
    let error = language::fill(Label::PromptBrokenLine, &[flaw.code(), &words]);
    vec![Line::new(language::string(Label::PromptBrokenHomebrew), Tone::Plain), Line::new(error, Tone::Bad)]
}

/// What no installed core takes, and a core that would.
fn no_core(missing: String, core: Option<Core>) -> Vec<Line> {
    let core = core.map_or("", |core| core.name);
    vec![Line::new(missing, Tone::Plain), Line::new(language::fill(Label::PromptCoreMissingFix, &[core]), Tone::Muted)]
}

/// The work still running; `jobs` may name none.
fn still_running(jobs: &str) -> Vec<Line> {
    let work = match jobs {
        "" => language::string(Label::PromptInstallRunning),
        jobs => language::fill(Label::PromptRestartRunning, &[jobs]),
    };
    vec![Line::new(work, Tone::Plain), Line::new(language::advice(Failure::TransfersRunning), Tone::Muted)]
}

pub fn blocked(name: &str, why: &Blocked) -> Prompt {
    let plain = |line: Label| vec![Line::new(language::string(line), Tone::Plain)];
    let back = Command::new(Key::B, language::string(Label::ButtonBack));
    let (title, facts, lines) = match why {
        Blocked::Repack(Refusal::SmallerDictionary { dictionary, advised }) => {
            let facts = vec![
                fact(Label::FactDictionarySize, rounded(*dictionary), Tone::Bad),
                fact(Label::FactFitsConsole, language::fill(Label::ValueOrLess, &[&rounded(*advised)]), Tone::Plain),
            ];
            (language::text(Label::PromptRepackTitle), facts, plain(Label::PromptRepackSmaller))
        }
        Blocked::Repack(Refusal::AnotherFormat { size, advised }) => {
            let facts = vec![
                fact(Label::FactArchiveSize, rounded(*size), Tone::Bad),
                fact(Label::FactFitsConsole, language::fill(Label::ValueOrLess, &[&rounded(*advised)]), Tone::Plain),
            ];
            (language::text(Label::PromptRepackTitle), facts, plain(Label::PromptRepackZip))
        }
        Blocked::Picture(error) => (language::text(error.label()), Vec::new(), Vec::new()),
        Blocked::Unreadable => (language::text(Label::PromptCannotRead), Vec::new(), Vec::new()),
        Blocked::NotCrashDump => (language::text(Label::PromptNotCrashDump), Vec::new(), Vec::new()),
        Blocked::Archive(fault) => (language::text(Label::PromptCannotExtract), Vec::new(), failed(fault.failure)),
        Blocked::Image(failure) => (language::text(Label::PromptCannotConvert), Vec::new(), image_lines(*failure)),
        Blocked::Card(action, failure) => {
            let title = match action {
                CardAction::Install => Label::PromptCannotInstall,
                CardAction::Save => Label::PromptCannotSave,
                CardAction::Convert => Label::PromptCannotConvert,
            };
            (language::text(title), Vec::new(), failed(*failure))
        }
        Blocked::Folder(failure) => (language::text(Label::PromptCannotUseFolder), Vec::new(), failed(*failure)),
        Blocked::Install(failure) => (language::text(Label::PromptCannotInstall), Vec::new(), failed(*failure)),
        Blocked::Launch(Unfit::Broken(broken)) => {
            (language::text(Label::PromptCannotLaunch), Vec::new(), broken_lines(broken.flaw))
        }
        Blocked::Launch(Unfit::Failure(failure)) => {
            (language::text(Label::PromptCannotLaunch), Vec::new(), failed(*failure))
        }
        Blocked::Core(system, core) => {
            let missing = language::fill(Label::PromptCoreMissing, &[language::text(system.name())]);
            (language::text(Label::PromptCannotLaunch), Vec::new(), no_core(missing, *core))
        }
        Blocked::Ending(system, ending, core) => {
            let missing = language::fill(Label::PromptCoreEndingMissing, &[language::text(system.name()), ending]);
            (language::text(Label::PromptCannotLaunch), Vec::new(), no_core(missing, *core))
        }
        Blocked::Target(target) => {
            let missing = language::fill(Label::EmuNoteNotInstalled, &[target]);
            let fix = language::fill(Label::PromptCoreMissingFix, &[target]);
            let lines = vec![Line::new(missing, Tone::Plain), Line::new(fix, Tone::Muted)];
            (language::text(Label::PromptCannotLaunch), Vec::new(), lines)
        }
        Blocked::Scan(failure) => (language::text(Label::PromptCannotScan), Vec::new(), failed(*failure)),
        Blocked::Edit(NotOpened::Refused(refusal)) => {
            let cause = match refusal {
                EditRefusal::TooLarge => language::fill(refusal.cause(), &[&language::size(EDIT_CAP_BYTES)]),
                other => language::string(other.cause()),
            };
            let mut lines = vec![Line::new(cause, Tone::Plain)];
            if let Some(way) = refusal.way_out() {
                lines.push(Line::new(language::string(way), Tone::Muted));
            }
            (language::text(Label::PromptCannotEdit), Vec::new(), lines)
        }
        Blocked::Edit(NotOpened::Failed(fault)) => {
            (language::text(Label::PromptCannotEdit), Vec::new(), failed(fault.failure))
        }
        Blocked::Crash { running } => (language::text(Label::PromptCannotCrash), Vec::new(), still_running(running)),
    };
    let name = match why {
        // These may name a game, not a file.
        Blocked::Card(..) | Blocked::Launch(_) | Blocked::Core(..) | Blocked::Ending(..) | Blocked::Target(_) => {
            name.to_string()
        }
        // A link, which only a slash tells from a file.
        Blocked::Install(_) if name.contains('/') => name.to_string(),
        _ => screens::file_name(name, NameRoom::Heading),
    };
    Prompt { facts, cancel: back, ..base(title, &name, lines) }
}

#[cfg(test)]
mod tests;
