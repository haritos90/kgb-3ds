//! Asks, then copies a title's icon and ExeFS files.

#[cfg(test)]
mod tests;

use std::io;

use server::catalog;
use server::failure::Failure;
use server::paths;
use server::platform::{Media, Worker};
use server::state::Note;
use server::title_id::Kind;
use server::titles::export::{self, Source, Wanted};
use ui::Label;
use ui::model::{Choice, Command, Icon, Key, Line, Prompt, Tone};

use super::{Ask, Effect, State};
use crate::app::App;
use crate::language;
use crate::nav::lane::Lane;

/// The icon's tick, then the ExeFS files'.
const ICON_ROW: usize = 0;
const EXEFS_ROW: usize = 1;

/// A title to export, and what of it is ticked.
pub struct Export {
    pub source: Source,
    pub icon: Option<Icon>,
    pub wanted: Wanted,
}

impl Export {
    /// The ticks flip with Select or a tap; Y exports.
    pub fn prompt(&self) -> Prompt {
        let tick = |label: Label, value: &str, is_on: bool| Choice {
            label: language::string(label),
            value: value.to_string(),
            tone: Tone::Plain,
            is_on,
            is_enabled: true,
            key: None,
        };
        let choices = vec![
            tick(Label::PromptExportIcon, export::ICON_FILE, self.wanted.icon),
            tick(Label::PromptExportExefs, "", self.wanted.exefs),
        ];
        Prompt {
            title_warning: None,
            subtitle: String::new(),
            title: language::string(Label::PromptExportTitle),
            name: self.source.name.clone(),
            lines: folder_lines(&export::folder(self.source.id)),
            cancel: Command::new(Key::B, language::string(Label::ButtonCancel)),
            facts: Vec::new(),
            choices,
            cursor: 0,
            alternative: Some(Command::new(Key::Select, language::string(Label::ButtonSelect))),
            icon: self.icon.clone(),
            confirm: Some(Command::new(Key::A, language::string(Label::ButtonExport))),
            is_dangerous: false,
            hint: String::new(),
        }
    }

    pub fn flip(&mut self, row: usize) {
        match row {
            ICON_ROW => self.wanted.icon = !self.wanted.icon,
            EXEFS_ROW => self.wanted.exefs = !self.wanted.exefs,
            _ => {}
        }
    }
}

/// `folder` split in two rows so no part is cut.
fn folder_lines(folder: &str) -> Vec<Line> {
    [format!("{}/", paths::parent(folder)), paths::name(folder).to_string()]
        .map(|row| Line::new(row, Tone::Muted))
        .into()
}

/// The export running; the job logs how it ended.
#[derive(Default)]
pub struct Exporting(Lane<io::Result<u64>>);

impl Exporting {
    /// No export runs; an ended one's result is dropped.
    pub fn is_idle(&self) -> bool {
        drop(self.0.take());
        self.0.is_free()
    }

    fn start(&self, app: &App, export: Export) {
        let (plat, sd, state) = (app.plat.clone(), app.sd.clone(), app.state.clone());
        let Export { source, wanted, .. } = export;
        let name = source.name.clone();
        let job = move || export::export(plat.as_ref(), sd.as_ref(), &state, &source, wanted);
        if !self.0.start_as(app, Worker::Copy, job) {
            app.state.log(Note::title_export_failed(&name, Failure::NoThread));
        }
    }
}

/// Whether title `id` is an app, so has an ExeFS.
pub(super) fn is_app(id: u64) -> bool {
    Kind::of(id) == Kind::Game || catalog::is_system_app(id)
}

impl State {
    /// Whether the selected title may be exported now.
    pub(super) fn can_export(&self, app: &App) -> bool {
        let is_current = self.built.is_some_and(|built| built.turn == app.plat.titles_turn());
        let game = self.current().and_then(|family| family.base.as_ref());
        is_current && game.is_some_and(|game| is_app(game.id)) && self.removal.is_free() && self.exporting.is_idle()
    }

    /// Asks what of the selected title or card to export.
    pub(super) fn ask_export(&self) -> Effect {
        let Some(family) = self.current() else { return Effect::None };
        let Some(game) = family.base.as_ref() else { return Effect::None };
        let source = Source { id: game.id, media: game.media.unwrap_or(Media::Sd), name: family.name.clone() };
        let icon = self.card_icon(self.current_look()).filter(|icon| !icon.is_empty());
        Effect::Ask(Ask::Export(Export { source, icon, wanted: Wanted { icon: true, exefs: false } }))
    }

    /// Starts the export asked for, as a job.
    pub fn export(&self, app: &App, export: Export) {
        self.exporting.start(app, export);
    }
}
