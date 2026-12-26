//! The question before a launch closes the app.

mod retro;
#[cfg(test)]
pub(super) mod tests;
mod work;

pub use self::retro::NotedJumps;
pub use self::work::{Launching, Outcome, Prep, finish};

use server::ds::twilight;
use server::ds::twilight::rename::{Kind, Rename};
use server::failure::Failure;
use server::loader::Target;
use server::paths;
use server::platform::{Media, Power, Title};
use server::retroarch::{self, Core};
use server::state::Note;
use server::titles::rows::Row;
use ui::Label;
use ui::model::{Command, Icon, Key, Line, Prompt, Tone};
use ui::screens::{self, NameRoom};

use super::{Ask, Effect, State};
use crate::app::App;
use crate::language;
use crate::nav::files::note_renames;
use crate::platform::Platform;

/// What a launch starts.
pub enum Start {
    Title(u64, Media),
    /// A `.3dsx` the loader runs once `jump` closes the app.
    Homebrew {
        path: String,
        target: Target,
        jump: Power,
    },
    /// A DS game file TWiLight Menu++ starts.
    DsGame {
        path: String,
    },
    /// A DS game TWiLight Menu++ cannot read, renamed first.
    Rename {
        rename: Rename,
    },
    /// An older system's game file `core` starts.
    Core {
        path: String,
        core: Core,
    },
    /// RetroArch's own menu: `core` alone, by the plain `jump`.
    Menu {
        core: Core,
        jump: Power,
    },
}

/// Runs `prepare` on the titles known; none while unread.
fn with_titles<T>(plat: &dyn Platform, prepare: impl Fn(Option<&[Title]>) -> Result<T, Failure>) -> Result<T, Failure> {
    let known = plat.with_known_titles_now(|titles, is_whole| match prepare(Some(titles)) {
        // The title may be among those not read.
        Err(Failure::TwilightMissing | Failure::LauncherMissing | Failure::CoreMissing) if !is_whole => {
            Err(Failure::TitlesUnread)
        }
        prepared => prepared,
    });
    known.unwrap_or_else(|| prepare(None))
}

/// `name` within `room`; the file at `path` keeps its ending.
pub(super) fn asked_name(name: &str, path: &str, room: NameRoom) -> String {
    if name == paths::name(path) { screens::file_name(name, room) } else { name.to_string() }
}

/// What to launch, and what launching would end.
pub struct Launch {
    /// A family's name, or a file's.
    pub name: String,
    pub start: Start,
    pub icon: Option<Icon>,
    /// Transfers, installs, scans and checks running now.
    pub jobs: usize,
}

impl Launch {
    #[cfg(test)]
    pub(in crate::nav) fn for_hint_test() -> Launch {
        Launch { name: String::new(), start: Start::Title(0, Media::Sd), icon: None, jobs: 0 }
    }

    /// Asks to launch `path`, a `.3dsx`, off-thread.
    pub fn homebrew(_app: &App, path: &str, name: String, icon: Option<Icon>) -> Effect {
        Effect::PrepareLaunch(Prep::Homebrew { path: path.to_string(), name, icon })
    }

    /// Asks to start DS game `path` off-thread.
    pub fn ds_game(_app: &App, path: &str, name: String, icon: Option<Icon>) -> Effect {
        Effect::PrepareLaunch(Prep::DsGame { path: path.to_string(), name, icon })
    }

    /// Like `ds_game`, for Files.
    pub fn ds_file(app: &App, path: &str) -> Effect {
        Launch::ds_game(app, path, paths::name(path).to_string(), None)
    }

    /// Whether its answer closes the app; a rename asks again.
    pub fn is_closing(&self) -> bool {
        !matches!(self.start, Start::Rename { .. })
    }

    /// Its name in the question, narrower beside an icon.
    fn heading(&self) -> String {
        let path = match &self.start {
            Start::Title(..) | Start::Menu { .. } => return self.name.clone(),
            Start::Homebrew { path, .. } | Start::DsGame { path } | Start::Core { path, .. } => path,
            Start::Rename { rename } => rename.game().0,
        };
        asked_name(&self.name, path, NameRoom::beside(self.icon.is_some()))
    }

    pub fn prompt(&self) -> Prompt {
        let line = |label| Line::new(language::string(label), Tone::Muted);
        let mut lines = match &self.start {
            Start::Title(..) => vec![line(Label::PromptLaunchCloses)],
            Start::Homebrew { .. } => vec![line(Label::PromptLaunchHomebrew), line(Label::PromptLaunchClosesOpens)],
            Start::DsGame { .. } => vec![line(Label::PromptLaunchDs), line(Label::PromptLaunchDsAutorun)],
            Start::Rename { rename, .. } => return renaming(self, rename),
            Start::Core { core, .. } => {
                vec![Line::new(language::fill(Label::PromptLaunchCore, &[core.name]), Tone::Muted)]
            }
            Start::Menu { core, .. } => {
                vec![Line::new(language::fill(Label::PromptLaunchCoreAlone, &[core.name]), Tone::Muted)]
            }
        };
        if self.jobs > 0 {
            let jobs = language::count(self.jobs as u64);
            lines.push(Line::alone(language::string(Label::PromptLaunchWarning), Tone::Warn));
            lines.push(Line::new(language::fill(Label::PromptLaunchCancels, &[&jobs]), Tone::Muted));
        }
        Prompt {
            title_warning: None,
            subtitle: String::new(),
            title: language::string(Label::PromptLaunchTitle),
            name: self.heading(),
            lines,
            cancel: Command::new(Key::B, language::string(Label::ButtonKeep)),
            facts: Vec::new(),
            choices: Vec::new(),
            cursor: 0,
            alternative: None,
            icon: self.icon.clone(),
            confirm: Some(Command::new(Key::A, language::string(Label::ButtonLaunch))),
            is_dangerous: self.jobs > 0,
            hint: String::new(),
        }
    }
}

/// Logs `moves`, lists them for undo, looks for games again.
pub(super) fn done(app: &App, moves: Vec<(String, String)>) {
    if moves.is_empty() {
        return;
    }
    moves.iter().for_each(|(_, to)| app.state.log(Note::renamed(to)));
    note_renames(app, app.storages.clone(), moves);
    app.plat.recheck_games();
}

/// The rename question: why, where to, and what goes along.
fn renaming(launch: &Launch, rename: &Rename) -> Prompt {
    let (from, to) = rename.game();
    let is_moved = rename.folder.is_some();
    let why = if is_moved { Label::PromptRenameFolderLetters } else { Label::PromptRenameLetters };
    // A move shows the new path, its name too.
    let say = |name: &str| {
        if is_moved {
            language::fill(Label::PromptRenameMovesTo, &[&paths::join(paths::parent(to), name)])
        } else {
            language::fill(Label::PromptRenameNewName, &[name])
        }
    };
    let files = [from, to].map(paths::name);
    let [old, goes] = screens::renaming(files, NameRoom::beside(launch.icon.is_some()), say);
    let mut lines = vec![Line::new(language::string(why), Tone::Muted), Line::new(goes, Tone::Plain)];
    if !rename.kinds.is_empty() {
        let kinds: Vec<String> = rename.kinds.iter().map(|kind| language::string(kind_label(*kind))).collect();
        let with = if is_moved { Label::PromptRenameMovedWith } else { Label::PromptRenameRenamedWith };
        lines.push(Line::new(language::fill(with, &[&kinds.join(", ")]), Tone::Muted));
    }
    let (title, confirm) = if is_moved {
        (Label::PromptRenameMoveTitle, Label::ButtonMove)
    } else {
        (Label::PromptRenameTitle, Label::ButtonRename)
    };
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: language::string(title),
        name: if launch.name == files[0] { old } else { launch.name.clone() },
        lines,
        cancel: Command::new(Key::B, language::string(Label::ButtonKeep)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: launch.icon.clone(),
        confirm: Some(Command::new(Key::A, language::string(confirm))),
        is_dangerous: false,
        hint: String::new(),
    }
}

/// A moving file's kind, as the rename question names it.
fn kind_label(kind: Kind) -> Label {
    match kind {
        Kind::Save => Label::RenamePartSave,
        Kind::Settings => Label::RenamePartSettings,
        Kind::BoxArt => Label::RenamePartBoxArt,
        Kind::Icon => Label::RenamePartIcon,
    }
}

impl State {
    /// Asks to launch the selected game or `.3dsx`.
    pub(super) fn launch(&self, app: &App) -> Effect {
        let icon = self.card_icon(self.current_look()).filter(|icon| !icon.is_empty());
        match self.current_row() {
            Some(Row::File { file, .. }) => return Launch::homebrew(app, &file.path, file.name().to_string(), icon),
            Some(row @ Row::Rom { rom, .. }) if twilight::starts(rom) => {
                return Launch::ds_game(app, &rom.path, row.name().to_string(), icon);
            }
            Some(row @ Row::Rom { rom, .. }) if retroarch::starts(rom) => {
                return Launch::retro_game(app, &rom.path, row.name().to_string(), icon);
            }
            _ => {}
        }
        let Some(family) = self.current() else { return Effect::None };
        let Some(game) = family.base.as_ref() else { return Effect::None };
        let (name, start) = (family.name.clone(), Start::Title(game.id, game.media.unwrap_or(Media::Sd)));
        Effect::Ask(Ask::Launch(Launch { name, start, icon, jobs: app.state.transfer_count() }))
    }

    /// Asks to start the game row's core with no game.
    pub(super) fn launch_retroarch(&self, app: &App) -> Effect {
        let Some(row @ Row::Rom { rom, .. }) = self.current_row() else { return Effect::None };
        let icon = self.card_icon(self.current_look()).filter(|icon| !icon.is_empty());
        Launch::retroarch(app, &rom.path, row.name().to_string(), icon)
    }
}
