//! The question before the downloaded release installs.

use server::config::AppUpdates;
use server::time::DateFormat;
use ui::Label;
use ui::model::{Command, Fact, Key, Line, Prompt, Tone};

use super::confirm::Ask;
use super::files::prompts;
use super::{Flow, Nav};
use crate::app::App;
use crate::language;

#[cfg(test)]
mod tests;

/// The kept release as the question names it.
pub struct Release {
    version: String,
    /// The package's size on the card.
    size: Option<u64>,
    /// When it landed, and the date format to show.
    downloaded: Option<(u64, DateFormat)>,
    /// Asked from System's row: it adds Back and Delete.
    is_from_system: bool,
}

impl Release {
    #[cfg(test)]
    pub(in crate::nav) fn for_hint_test(is_from_system: bool) -> Release {
        Release { version: String::new(), size: None, downloaded: None, is_from_system }
    }

    /// The release waiting to install; none when nothing waits.
    pub fn of(app: &App, is_from_system: bool) -> Option<Release> {
        let kept = app.kept_to_install()?;
        let downloaded = kept.downloaded.map(|at| (at, app.state.settings().date));
        Some(Release { version: kept.ready.version, size: kept.size, downloaded, is_from_system })
    }

    pub fn prompt(&self) -> Prompt {
        let fact =
            |label: Label, value: String| Fact { label: language::string(label), value, tone: Tone::Plain, mark: None };
        let size = self.size.map(|bytes| fact(Label::FactSize, language::size(bytes)));
        let installed = fact(Label::FactInstalled, server::VERSION.into());
        let downloaded = self.downloaded.filter(|_| self.is_from_system);
        let downloaded = downloaded.map(|(at, format)| fact(Label::FactDownloaded, language::date(at, format)));
        let (cancel, alternative, hint) = if self.is_from_system {
            (Label::ButtonBack, Some(Command::new(Key::X, language::string(Label::ButtonDelete))), String::new())
        } else {
            (Label::ButtonNotNow, None, language::string(Label::PromptUpdateKept))
        };
        let lines = vec![Line::new(language::string(Label::PromptUpdateRestarts), Tone::Plain)];
        Prompt {
            cancel: Command::new(Key::B, language::string(cancel)),
            facts: size.into_iter().chain([installed]).chain(downloaded).collect(),
            alternative,
            confirm: Some(Command::new(Key::Y, language::string(Label::ButtonInstall))),
            hint,
            ..prompts::base(
                &language::string(Label::PromptInstallUpdate),
                &format!("{} {}", server::NAME, self.version),
                lines,
            )
        }
    }

    /// Whether the release it names still waits.
    fn is_current(&self, app: &App) -> bool {
        app.update_to_install().is_some_and(|ready| ready.version == self.version)
    }

    /// Whether B means Not now, kept for this version.
    pub fn is_declinable(&self) -> bool {
        !self.is_from_system
    }

    /// B: at start, the version is not asked about again.
    pub fn put_off(&self, app: &App) {
        if self.is_declinable() {
            app.decline_update(&self.version);
        }
    }
}

impl Nav {
    /// Opens the start question once for each release.
    pub(super) fn raise_release(&mut self, app: &App) {
        if let Some(Ask::Release(release)) = &self.ask
            && !release.is_current(app)
        {
            self.ask = None;
        }
        if self.ask.is_some() || self.notes.is_some() || self.is_editing() {
            return;
        }
        let is_manual = app.homebrew.has_manual_ask();
        let asks = is_manual || (app.state.settings().app_check == AppUpdates::Download && app.can_update());
        let Some(ready) = app.update_to_install().filter(|_| asks) else { return };
        if !is_manual && self.settled_release.as_deref() == Some(ready.version.as_str()) {
            return;
        }
        let is_declined = !is_manual && app.homebrew.is_declined(&ready.version);
        self.settled_release = Some(ready.version);
        if is_manual {
            app.homebrew.take_manual_ask();
        }
        if let Some(release) = Release::of(app, false).filter(|_| !is_declined) {
            self.open(Ask::Release(release));
        }
    }

    /// X on System's question: file, row and answer go.
    pub(super) fn delete_release(&mut self, app: &App) -> Flow {
        app.delete_update();
        self.settled_release = None;
        Flow::Stay
    }
}
