//! The vim mode: Normal, Insert, Replace and Visual keys.

mod cursor;
mod insert;
mod line;
mod motion;
mod normal;
mod object;
mod operate;
mod page;
mod replace;
mod visual;

use super::{Document, UNDO_CAP_BYTES, clusters};
use crate::model::{Back, CaretMove, KeyAction, VimBoard, VimMode, VimNote};

use self::cursor::Cursor;
use self::motion::{Context, Move, Want};

/// How long the second `j` of `jj` may take.
pub const JJ_WAIT_MS: u64 = 1000;

/// The largest count, enough for any file open to edit.
const MOST_COUNT: usize = u16::MAX as usize;

/// A key as the vim mode reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VimKey {
    Char(char),
    Backspace,
    NewLine,
    Escape,
    /// The D-pad, or a key of the Move page.
    Move(CaretMove),
    /// Deletes after the caret, as a strip word does.
    Delete,
}

/// What the wiring does past the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    Save,
    /// Close, asking first if something is unsaved.
    Close,
    SaveThenClose,
    /// Close, dropping what is unsaved.
    Discard,
}

/// The text deletes and yanks keep, for `p` and `P`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Register {
    pub text: String,
    /// Whole lines, each with its line end.
    pub is_lines: bool,
}

/// An operator waiting for its move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operator {
    Delete,
    Change,
    Yank,
}

impl Operator {
    fn of(character: char) -> Option<Operator> {
        match character {
            'd' => Some(Operator::Delete),
            'c' => Some(Operator::Change),
            'y' => Some(Operator::Yank),
            _ => None,
        }
    }
}

/// Keys of a command not yet whole.
#[derive(Clone, Debug, Default)]
struct Pending {
    /// Digits before the operator, then after it.
    count: usize,
    count_after: usize,
    operator: Option<Operator>,
    /// `g`, `r`, or a text object's `i` or `a`.
    prefix: Option<char>,
    /// The command's keys, counts left out, for `.`.
    keys: Vec<VimKey>,
}

impl Pending {
    fn has_count(&self) -> bool {
        self.count > 0 || self.count_after > 0
    }

    fn total(&self) -> usize {
        self.count.max(1).saturating_mul(self.count_after.max(1)).min(MOST_COUNT)
    }
}

/// A change `.` can make again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Change {
    /// None when the command had no count.
    count: Option<usize>,
    keys: Vec<VimKey>,
    /// Made in Visual: the size it covered.
    area: Option<visual::Area>,
}

/// The vim mode's state beside a document.
pub struct Vim {
    mode: VimMode,
    pending: Pending,
    register: Register,
    /// The last change, for `.`.
    repeat: Option<Change>,
    /// Keys of the change being made, until it ends.
    change: Option<Change>,
    insert: insert::Insert,
    /// Visual's start; the caret is its other end.
    anchor: usize,
    want: Want,
    /// What the screen's last line says.
    note: Option<VimNote>,
    /// The search or ex line being typed.
    line: Option<line::Line>,
    search: Option<line::Search>,
    is_replaying: bool,
}

impl Default for Vim {
    fn default() -> Vim {
        Vim::new()
    }
}

impl Vim {
    pub fn new() -> Vim {
        Vim {
            mode: VimMode::Normal,
            pending: Pending::default(),
            register: Register::default(),
            repeat: None,
            change: None,
            insert: insert::Insert::default(),
            anchor: 0,
            want: Want::Here,
            note: None,
            line: None,
            search: None,
            is_replaying: false,
        }
    }

    pub fn mode(&self) -> VimMode {
        self.mode
    }

    /// B closes: Normal, with nothing typed toward a command.
    pub fn can_close(&self) -> bool {
        self.mode == VimMode::Normal && self.line.is_none() && self.pending().is_empty()
    }

    /// What B does: closes from an idle Normal, else escapes.
    pub fn back(&self) -> Back {
        if self.can_close() { Back::Close } else { Back::Escape }
    }

    /// What the keyboard's keys do now.
    pub fn board(&self) -> VimBoard {
        if let Some(line) = self.line_board() {
            return line;
        }
        match self.mode {
            VimMode::Insert | VimMode::Replace => VimBoard::Insert,
            VimMode::Normal | VimMode::Visual | VimMode::VisualLine => VimBoard::Commands,
        }
    }

    /// Insert or Replace: keys type into the file.
    fn is_typing(&self) -> bool {
        matches!(self.mode, VimMode::Insert | VimMode::Replace)
    }

    pub fn register(&self) -> &Register {
        &self.register
    }

    /// The keys typed toward a command, as vim shows them.
    pub fn pending(&self) -> String {
        let pending = &self.pending;
        let count = |count: usize| if count > 0 { count.to_string() } else { String::new() };
        let operator = pending.operator.map(|operator| match operator {
            Operator::Delete => 'd',
            Operator::Change => 'c',
            Operator::Yank => 'y',
        });
        let mut shown = count(pending.count);
        shown.extend(operator);
        shown.push_str(&count(pending.count_after));
        shown.extend(pending.prefix);
        shown
    }

    pub fn note(&self) -> Option<VimNote> {
        self.note
    }

    /// Bytes the register and the kept keys hold.
    pub fn held_bytes(&self) -> usize {
        let changes = [&self.repeat, &self.change].into_iter().flatten().map(|change| change.keys.capacity());
        let keys = changes.sum::<usize>() + self.pending.keys.capacity() + self.insert.held_keys();
        let replaced = self.insert.replaced.held_bytes();
        self.register.text.capacity() + keys * size_of::<VimKey>() + self.line_bytes() + replaced
    }

    /// A keyboard key, as the vim mode reads it.
    pub fn press_action(&mut self, document: &mut Document, action: KeyAction, now_ms: u64) -> Option<Ask> {
        let is_normal = self.mode == VimMode::Normal;
        let key = match action {
            KeyAction::Char(character) => VimKey::Char(character),
            KeyAction::Space => VimKey::Char(' '),
            KeyAction::Tab => VimKey::Char('\t'),
            KeyAction::Enter => VimKey::NewLine,
            KeyAction::Backspace => VimKey::Backspace,
            KeyAction::Move(motion) => VimKey::Move(motion),
            KeyAction::DeleteToEnd if self.is_typing() => return self.delete_to_end(document, now_ms),
            KeyAction::DeleteToEnd => VimKey::Char('D'),
            KeyAction::Undo if is_normal => VimKey::Char('u'),
            KeyAction::Redo if is_normal => VimKey::Char('U'),
            KeyAction::Undo
            | KeyAction::Redo
            | KeyAction::Shift
            | KeyAction::Page(_)
            | KeyAction::Clear
            | KeyAction::System => return None,
        };
        self.press(document, key, now_ms)
    }

    /// Does what `key` does; says what the wiring must do.
    #[optimize(size)]
    pub fn press(&mut self, document: &mut Document, key: VimKey, now_ms: u64) -> Option<Ask> {
        if !self.is_replaying {
            self.note = None;
        }
        if self.line.is_some() {
            let ask = self.line_key(document, key);
            document.history.fit(UNDO_CAP_BYTES.saturating_sub(self.held_bytes()));
            return ask;
        }
        let ask = match self.mode {
            VimMode::Insert | VimMode::Replace => {
                self.insert_key(document, key, now_ms);
                None
            }
            VimMode::Visual | VimMode::VisualLine => {
                self.visual(document, key);
                None
            }
            VimMode::Normal => {
                settle(document, false);
                self.normal(document, key)
            }
        };
        document.history.fit(UNDO_CAP_BYTES.saturating_sub(self.held_bytes()));
        ask
    }

    /// A D-pad or Move page key.
    #[optimize(size)]
    fn moved(&mut self, document: &mut Document, motion: CaretMove) {
        let vim = match motion {
            CaretMove::Left => Move::Left,
            CaretMove::Right => Move::Right,
            CaretMove::WordLeft => Move::WordBack,
            CaretMove::WordRight => Move::WordStart,
            CaretMove::LineStart => Move::LineStart,
            CaretMove::LineEnd => Move::LineEnd,
            CaretMove::FileStart => Move::Top,
            CaretMove::FileEnd => Move::Bottom,
            CaretMove::Up | CaretMove::Down | CaretMove::PageUp | CaretMove::PageDown => {
                return self.by_rows(document, motion);
            }
        };
        self.motion(document, vim);
    }

    /// Up and down by rows as drawn, for the D-pad.
    #[optimize(size)]
    fn by_rows(&mut self, document: &mut Document, motion: CaretMove) {
        if self.pending.operator.is_some() {
            let vim = if matches!(motion, CaretMove::Up | CaretMove::PageUp) { Move::Up } else { Move::Down };
            return self.motion(document, vim);
        }
        let count = self.pending.total();
        let has_end = self.mode != VimMode::Normal;
        let (from, from_row) = (document.caret(), document.caret_row());
        let want = motion::resolved(Cursor::new(document.text(), from), self.want);
        for _ in 0..count {
            if !document.move_caret(motion) {
                break;
            }
        }
        let text = document.text();
        if document.caret() == text.len() && text.ends_with('\n') {
            // Vim has no line after a last line end.
            document.move_caret(CaretMove::Up);
        }
        let row = document.caret_row();
        if row == from_row {
            document.put_caret(from);
            self.pending = Pending::default();
            return;
        }
        let start = document.rows[row].start as usize;
        let line = Cursor::new(document.text(), start);
        let landed = match want {
            Want::Column(_) if start == line.start() => motion::column_in(line, want, has_end),
            _ => document.caret(),
        };
        document.put_caret(landed);
        settle(document, has_end);
        self.want = want;
        self.pending = Pending::default();
    }

    fn context(&self) -> Context {
        let has_end = self.mode != VimMode::Normal;
        Context {
            count: self.pending.total(),
            has_count: self.pending.has_count(),
            operator: self.pending.operator,
            has_end,
            is_visual: matches!(self.mode, VimMode::Visual | VimMode::VisualLine),
            want: self.want,
        }
    }

    /// A move alone, or the end of an operator's text.
    #[optimize(size)]
    fn motion(&mut self, document: &mut Document, vim: Move) {
        let context = self.context();
        let target = motion::apply(document.text(), document.caret(), vim, context);
        match (target, self.pending.operator) {
            (Some(target), Some(operator)) => self.operate(document, operator, target),
            (Some(target), None) => {
                document.put_caret(target.at);
                settle(document, context.has_end);
                self.want = target.want;
            }
            (None, _) => {}
        }
        self.pending = Pending::default();
    }

    /// Keeps the command's keys as the change `.` makes again.
    fn changed(&mut self) {
        if self.is_replaying {
            return;
        }
        let count = self.pending.has_count().then(|| self.pending.total());
        let change = Change { count, keys: std::mem::take(&mut self.pending.keys), area: None };
        if self.is_typing() {
            self.change = Some(change);
        } else {
            self.repeat = Some(change);
        }
    }

    /// Keeps `text` for `p`, unless it passes the cap.
    fn keep(&mut self, text: String, is_lines: bool) {
        self.register = if text.len() <= UNDO_CAP_BYTES { Register { text, is_lines } } else { Register::default() };
    }
}

/// Keeps the caret where vim lets it stand.
fn settle(document: &mut Document, has_end: bool) {
    let text = document.text();
    let mut at = document.caret();
    if at == text.len() && text.ends_with('\n') {
        at = Cursor::new(text, text.len() - 1).start();
    }
    let cursor = Cursor::new(text, at);
    if cursor.is_at_end() && !has_end {
        at = cursor.last();
    }
    let at = clusters::settle(text, at);
    if at != document.caret() {
        document.put_caret(at);
    }
}

#[cfg(test)]
mod tests;
