//! Insert and Replace: typing, `jj` for Escape, the count's repeats.

use super::super::history::Join;
use super::super::{Document, UNDO_CAP_BYTES, clusters, words};
use super::cursor::{Cursor, is_white};
use super::replace::Replaced;
use super::{Ask, Change, JJ_WAIT_MS, Vim, VimKey, settle};
use crate::model::{CaretMove, VimMode};

/// Keys kept for an insert's count and `.`.
const MOST_KEYS: usize = 512;

/// One stay in Insert mode.
#[derive(Clone, Debug, Default)]
pub struct Insert {
    /// Begun by `o` or `O`: each repeat opens a line.
    opens_line: bool,
    count: usize,
    /// Keys typed in this stay, for the count's repeats.
    typed: Vec<VimKey>,
    /// A first `j` waiting for its second.
    jot: Option<Jot>,
    /// A D-pad move ended the change; typing starts another.
    is_moved: bool,
    /// Past `MOST_KEYS`: no longer kept.
    is_too_long: bool,
    /// In Replace, what typing wrote over.
    pub(super) replaced: Replaced,
}

/// When a `j` was typed, and the caret after it.
#[derive(Clone, Copy, Debug)]
struct Jot {
    at_ms: u64,
    caret: usize,
}

impl Insert {
    pub fn new(count: usize, opens_line: bool) -> Insert {
        Insert { opens_line, count, ..Insert::default() }
    }

    pub fn held_keys(&self) -> usize {
        self.typed.capacity()
    }
}

impl Vim {
    /// `i a I A o O`: Insert, the caret placed.
    #[optimize(size)]
    pub(super) fn begin_insert(&mut self, document: &mut Document, command: char) {
        let count = self.pending.total();
        document.history.hold();
        let cursor = Cursor::new(document.text(), document.caret());
        let (start, end, at) = (cursor.start(), cursor.end(), cursor.at);
        let after = if cursor.is_at_end() { at } else { clusters::next(cursor.text, at) };
        let typed_from = first_typed(cursor);
        let newline = document.newline().as_str();
        match command {
            'a' => document.put_caret(after),
            'I' => document.put_caret(typed_from),
            'A' => document.put_caret(end),
            'o' => {
                document.replace(end, end, newline, Join::Alone);
            }
            'O' => {
                document.replace(start, start, newline, Join::Alone);
                document.put_caret(start);
            }
            _ => {}
        }
        self.enter_insert(count, matches!(command, 'o' | 'O'));
    }

    #[optimize(size)]
    pub(super) fn insert_key(&mut self, document: &mut Document, key: VimKey, now_ms: u64) {
        if key == VimKey::Char('j') && self.is_second_j(document, now_ms) {
            self.take_back(document);
            self.insert.typed.pop();
            if let Some(change) = self.change.as_mut() {
                change.keys.pop();
            }
            return self.end_insert(document);
        }
        self.insert.jot = None;
        match key {
            VimKey::Escape => return self.end_insert(document),
            VimKey::Move(motion) => return self.insert_move(document, motion),
            _ => {}
        }
        if self.insert.is_moved {
            // Vim starts the change again, as `i` or `R`.
            self.insert = Insert { count: 1, ..Insert::default() };
            let command = if self.mode == VimMode::Replace { 'R' } else { 'i' };
            if !self.is_replaying {
                self.change = Some(Change { count: Some(1), keys: vec![VimKey::Char(command)], area: None });
            }
        }
        self.type_in_mode(document, key);
        if key == VimKey::Char('j') && !self.is_replaying {
            self.insert.jot = Some(Jot { at_ms: now_ms, caret: document.caret() });
        }
        if self.insert.typed.len() >= MOST_KEYS && !self.is_replaying {
            self.insert = Insert { is_too_long: true, ..std::mem::take(&mut self.insert) };
            self.insert.typed = Vec::new();
            (self.change, self.repeat) = (None, None);
        }
        if self.insert.is_too_long {
            return;
        }
        self.insert.typed.push(key);
        if let Some(change) = self.change.as_mut().filter(|_| !self.is_replaying) {
            change.keys.push(key);
        }
    }

    /// A second `j` in time, the caret not moved.
    fn is_second_j(&self, document: &Document, now_ms: u64) -> bool {
        let jot = self.insert.jot.filter(|_| !self.is_replaying);
        jot.is_some_and(|jot| now_ms.saturating_sub(jot.at_ms) <= JJ_WAIT_MS && jot.caret == document.caret())
    }

    /// Escape: the count's repeats, then the caret back one.
    #[optimize(size)]
    fn end_insert(&mut self, document: &mut Document) {
        let typed = std::mem::take(&mut self.insert.typed);
        if self.insert.count > 1 && !self.insert.is_too_long {
            self.type_again(document, &typed, self.insert.count - 1);
        }
        let cursor = Cursor::new(document.text(), document.caret());
        if cursor.at > cursor.start() {
            document.put_caret(clusters::previous(document.text(), cursor.at));
        }
        document.release_step();
        self.mode = VimMode::Normal;
        self.want = super::Want::Here;
        self.insert.replaced = Replaced::default();
        self.finish_change();
    }

    /// The stay's keys typed `times` more, put as one edit.
    #[optimize(size)]
    fn type_again(&self, document: &mut Document, typed: &[VimKey], times: usize) {
        let (text, caret, newline) = (document.text(), document.caret(), document.newline().as_str());
        let is_replacing = self.mode == VimMode::Replace;
        let opened = self.insert.opens_line.then_some(VimKey::NewLine);
        let line_end = Cursor::new(text, caret).end();
        let past = |at: usize| if at < line_end { clusters::next(text, at) } else { at };
        // Text up to the caret; where the rest starts.
        let (mut before, mut rest) = (text[..caret].to_string(), caret);
        let mut first = caret;
        // Where Backspace returns to in Replace.
        let mut steps = Vec::new();
        for _ in 0..times {
            let was = (before.len(), rest);
            steps.clear();
            for key in opened.iter().chain(typed) {
                let mut letter = [0; 4];
                let (piece, after) = match *key {
                    VimKey::Char(character) => {
                        (&*character.encode_utf8(&mut letter), if is_replacing { past(rest) } else { rest })
                    }
                    VimKey::NewLine => (newline, rest),
                    VimKey::Delete => ("", past(rest)),
                    VimKey::Backspace if is_replacing => {
                        // Back past where it began, it is typed once.
                        let Some((end, start)) = steps.pop() else { return };
                        before.truncate(end);
                        rest = start;
                        continue;
                    }
                    VimKey::Backspace => {
                        before.truncate(clusters::previous(&before, before.len()));
                        first = first.min(before.len());
                        continue;
                    }
                    VimKey::Escape | VimKey::Move(_) => continue,
                };
                if before.len() + piece.len() + (text.len() - after) > document.most {
                    continue;
                }
                if !piece.is_empty() {
                    steps.push((before.len(), rest));
                }
                before.push_str(piece);
                rest = after;
            }
            if (before.len(), rest) == was {
                break;
            }
        }
        document.replace(first, rest, &before[first..], Join::Typing);
    }

    /// A key typed as the mode types it.
    fn type_in_mode(&mut self, document: &mut Document, key: VimKey) {
        if self.mode == VimMode::Replace { self.replace_key(document, key) } else { type_key(document, key) }
    }

    /// Takes back the last letter; Replace restores what was there.
    fn take_back(&mut self, document: &mut Document) {
        if self.mode == VimMode::Replace {
            self.put_back(document);
        } else {
            document.backspace();
        }
    }

    /// A strip word: Insert replaces the caret's word, Replace overwrites.
    pub fn put_word(&mut self, document: &mut Document, word: &str, now_ms: u64) {
        if !self.is_typing() {
            return;
        }
        let (text, caret) = (document.text(), document.caret());
        let (start, end) = words::around(text, caret);
        let places = |from: usize, to: usize| {
            std::iter::successors(Some(from), |at| Some(clusters::next(text, *at))).take_while(|at| *at < to).count()
        };
        if self.mode == VimMode::Replace {
            // Back over what this stay wrote of it, then over.
            let before = places(start, caret);
            let back = before.min(self.insert.replaced.keys());
            let kept = (0..before - back).fold(0, |at, _| clusters::next(word, at));
            let keys = std::iter::repeat_n(VimKey::Backspace, back).chain(word[kept..].chars().map(VimKey::Char));
            return self.type_keys(document, keys.collect(), now_ms);
        }
        let erased = std::iter::repeat_n(VimKey::Backspace, places(start, caret));
        let deleted = std::iter::repeat_n(VimKey::Delete, places(caret, end));
        self.type_keys(document, erased.chain(deleted).chain(word.chars().map(VimKey::Char)).collect(), now_ms);
    }

    /// Insert's New line key that deletes to the line's end.
    pub(super) fn delete_to_end(&mut self, document: &mut Document, now_ms: u64) -> Option<Ask> {
        let cursor = Cursor::new(document.text(), document.caret());
        let places = std::iter::successors(Some(cursor.at), |at| Some(clusters::next(cursor.text, *at)));
        let count = places.take_while(|at| *at < cursor.end()).count();
        self.type_keys(document, vec![VimKey::Delete; count], now_ms);
        None
    }

    /// Keys typed in Insert as one, never read as `jj`.
    fn type_keys(&mut self, document: &mut Document, keys: Vec<VimKey>, now_ms: u64) {
        for key in keys {
            self.insert.jot = None;
            self.insert_key(document, key, now_ms);
        }
        self.insert.jot = None;
        document.history.fit(UNDO_CAP_BYTES.saturating_sub(self.held_bytes()));
    }

    /// The change typed so far becomes the one `.` repeats.
    fn finish_change(&mut self) {
        if let Some(mut change) = self.change.take().filter(|_| !self.is_replaying) {
            change.keys.push(VimKey::Escape);
            self.repeat = Some(change);
        }
    }

    /// The D-pad in Insert: no wrapping, a new undo step.
    fn insert_move(&mut self, document: &mut Document, motion: CaretMove) {
        document.history.close();
        self.finish_change();
        self.insert.count = 1;
        self.insert.is_moved = true;
        let cursor = Cursor::new(document.text(), document.caret());
        let (start, at) = (cursor.start(), cursor.at);
        let is_at_end = cursor.is_at_end();
        match motion {
            CaretMove::Left if at > start => document.put_caret(clusters::previous(document.text(), at)),
            CaretMove::Right if !is_at_end => document.put_caret(clusters::next(document.text(), at)),
            CaretMove::Left | CaretMove::Right => {}
            _ => self.moved(document, motion),
        }
        settle(document, true);
    }
}

/// What a key types in Insert mode.
pub(super) fn type_key(document: &mut Document, key: VimKey) {
    let mut typed = [0; 4];
    match key {
        VimKey::Char(character) => {
            document.type_text(character.encode_utf8(&mut typed));
        }
        VimKey::Backspace => {
            document.backspace();
        }
        VimKey::NewLine => {
            document.type_text(document.newline().as_str());
        }
        VimKey::Delete => {
            let cursor = Cursor::new(document.text(), document.caret());
            if !cursor.is_at_end() {
                let next = clusters::next(cursor.text, cursor.at);
                document.replace(cursor.at, next, "", Join::Alone);
            }
        }
        VimKey::Escape | VimKey::Move(_) => {}
    }
}

/// `I`: the first character not blank, or the end.
fn first_typed(cursor: Cursor) -> usize {
    let line = &cursor.text[cursor.start()..cursor.end()];
    cursor.start() + line.find(|character| !is_white(character)).unwrap_or(line.len())
}
