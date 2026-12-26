//! The text editor on both screens: a file opened whole.

mod enter;
mod input;
mod save;
#[cfg(test)]
pub(in crate::nav) mod tests;

use std::time::Instant;

use server::config::EditorKeys;
use server::failure::{Failure, Fault};
use server::platform::{Fs, Title};
use server::state::{Note, State as Server};
use server::text::edit::{self, NotOpened, Saved};
use server::undo::Seen;
use ui::Label;
use ui::edit::{Document, Vim};
use ui::model::{Back, Bottom, Key, Keyboard, Top, VimBoard};
use ui::screens::{EDITOR_LAYOUT, words_shown};

pub use self::enter::Entering;
pub use self::save::{Changed, DISCARD, Then, Unsaved};
use super::looks::Item;
use super::prompts::Blocked;
use super::{Ask, Frame, Page, State};
use crate::app::App;
use crate::language;
use crate::nav::control::Control;
use crate::nav::lane::Lane;

/// A file read and laid out, before any key.
pub struct Loaded {
    path: String,
    document: Document,
    has_bom: bool,
    seen: Seen,
}

/// What a save gave back, and the text it wrote.
struct Wrote {
    result: Result<Saved, Fault>,
    text: String,
}

/// The file being edited, its keys and its saves.
pub struct Session {
    path: String,
    document: Document,
    /// The vim mode beside the document; none for standard keys.
    vim: Option<Vim>,
    /// The page, shift and keyboard the keys are on.
    keyboard: Keyboard,
    has_bom: bool,
    /// The file as last read or written.
    seen: Seen,
    saving: Lane<Wrote>,
    /// What follows a save that ends well.
    then: Option<Then>,
    /// A save ended that the app's leaving waited for.
    is_exit_due: bool,
    began: Instant,
}

/// Why `why` is logged.
fn fault_of(why: &NotOpened) -> Fault {
    match why {
        NotOpened::Refused(refusal) => refusal.failure().into(),
        NotOpened::Failed(fault) => fault.clone(),
    }
}

/// Reads `item` whole and wraps its rows.
pub fn read(fs: &dyn Fs, state: &Server, item: &Item) -> Result<Loaded, Blocked> {
    let failed = |why: NotOpened| {
        state.log(Note::view_failed(item.name(), fault_of(&why)));
        Blocked::Edit(why)
    };
    if edit::is_busy(state, &item.path) {
        return Err(failed(NotOpened::Failed(Failure::TransfersRunning.into())));
    }
    let opened = edit::open(fs, state, &item.path).map_err(failed)?;
    let most = opened.most_text();
    let document = Document::new(opened.text, most, &EDITOR_LAYOUT);
    Ok(Loaded { path: item.path.clone(), document, has_bom: opened.has_bom, seen: opened.seen })
}

impl Session {
    fn new(loaded: Loaded, keys: EditorKeys) -> Session {
        let vim = (keys == EditorKeys::Vim).then(Vim::new);
        let mut session = Session {
            path: loaded.path,
            document: loaded.document,
            vim,
            keyboard: Keyboard::default(),
            has_bom: loaded.has_bom,
            seen: loaded.seen,
            saving: Lane::default(),
            then: None,
            is_exit_due: false,
            began: Instant::now(),
        };
        session.follow_vim();
        session
    }

    /// The keys say what the vim mode says.
    fn follow_vim(&mut self) {
        self.keyboard.vim = self.vim.as_ref().map(Vim::board);
        self.keyboard.back = self.vim.as_ref().map_or(Back::Close, Vim::back);
    }

    /// Milliseconds since the file opened, for the vim mode's waits.
    fn now_ms(&self) -> u64 {
        u64::try_from(self.began.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    /// The keyboard as shown, with the file's words.
    fn board(&self) -> Keyboard {
        let mut board = self.keyboard.clone();
        board.can_save = self.document.is_unsaved();
        board.can_undo = self.document.can_undo();
        board.can_redo = self.document.can_redo();
        if matches!(board.vim, None | Some(VimBoard::Insert)) {
            let mut words = self.document.word_strip();
            words.truncate(words_shown(language::current(), board.vim, &words));
            board.words = words;
        }
        board
    }

    /// The folder and the name; a storage's colon is dropped.
    fn names(&self) -> (String, String) {
        let folder = server::paths::parent(&self.path).trim_end_matches('/');
        let folder = folder.strip_prefix("/:").map_or_else(|| folder.to_string(), |rest| format!("/{rest}"));
        (format!("{folder}/"), server::paths::name(&self.path).to_string())
    }
}

impl State {
    /// Opens `item` in the editor once read.
    pub(super) fn edit_text(&mut self, item: Item) {
        self.page = Page::Edit;
        self.opening.open(item);
    }

    /// The path of the file being read in or open.
    pub(super) fn edited(&self) -> impl Iterator<Item = &str> {
        let opening = self.opening.items().map(|item| item.path.as_str());
        opening.chain(self.session.iter().map(|session| session.path.as_str()))
    }

    /// Whether a file is open in the editor.
    pub fn is_editing(&self) -> bool {
        self.session.is_some()
    }

    /// Whether vim waits for keys that a move would finish.
    pub fn is_vim_waiting(&self) -> bool {
        self.session.as_ref().and_then(|session| session.vim.as_ref()).is_some_and(|vim| !vim.can_close())
    }

    /// Whether text is unsaved, or its save or change runs.
    pub fn holds_text(&self) -> bool {
        self.entry_lanes.iter().any(Lane::is_running)
            || self.session.as_ref().is_some_and(|session| session.document.is_unsaved() || !session.saving.is_free())
    }

    /// Asks about the text before `next`; not while it saves.
    pub fn ask_to_save(&self, app: &App, next: Label) -> Option<Ask> {
        let session = self.session.as_ref().filter(|session| session.saving.is_free())?;
        Some(Ask::SaveChanges(Unsaved::new(app, &session.path, Then::Close).before(next)))
    }

    /// The editor closes, its text dropped.
    pub fn leave_edit(&mut self) {
        self.session = None;
        self.opening.close();
        self.page = Page::List;
    }

    /// True once when a save the app awaited ended.
    pub fn take_exit_due(&mut self) -> bool {
        self.session.as_mut().is_some_and(|session| std::mem::take(&mut session.is_exit_due))
    }

    /// Takes a finished read or save; may raise a question.
    pub(super) fn edit_prepare(&mut self, frame: &Frame) -> Option<Ask> {
        let is_opening = self.page == Page::Edit && self.session.is_none();
        let step = self.opening.advance(frame.app, is_opening, read);
        let blocked = self.take_step(step);
        if let Some(loaded) = self.opening.take() {
            self.session = Some(Session::new(loaded, frame.settings.editor_keys));
        }
        if self.page != Page::Edit {
            self.session = None;
        }
        blocked.or_else(|| self.saved(frame))
    }

    /// B while the file is still being read.
    fn cancel_opening(&mut self) {
        self.opening.close();
        self.page = Page::List;
    }

    pub(super) fn edit_top(&self, frame: &Frame) -> Top {
        let Some(session) = &self.session else { return Top::Files(self.list(frame)) };
        let (folders, name) = session.names();
        Top::Editor(match &session.vim {
            Some(vim) => vim.page(&session.document, folders, name),
            None => session.document.page(folders, name),
        })
    }

    pub(super) fn edit_bottom(&self, frame: &Frame, titles: &[Title]) -> Bottom {
        match &self.session {
            Some(session) => Bottom::Keyboard(session.board()),
            None => Bottom::FilePanel(self.panel(frame, titles)),
        }
    }

    /// The key line; vim draws its own.
    pub(super) fn edit_controls(&self) -> Vec<Control> {
        let Some(session) = &self.session else { return vec![Control::named(&[Key::B], Label::ControlBack)] };
        let back = if session.keyboard.back == Back::Escape { Label::KeyEscape } else { Label::ControlExit };
        vec![
            Control::named(&[Key::A], Label::HintEnter),
            Control::named(&[Key::B], back),
            Control::named(&[Key::L, Key::R], Label::HintPages),
        ]
    }
}
