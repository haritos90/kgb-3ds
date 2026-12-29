//! Operators over a move's text, put, replace, and undo's caret.

use super::super::history::Join;
use super::super::{Document, Restored, clusters, rows};
use super::cursor::{Cursor, is_white};
use super::motion::{Kind, Target, Want};
use super::{Operator, Vim, settle};
use crate::model::VimMode;

/// What a move or object spans, before vim adjusts it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reach {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
    pub is_fixed: bool,
    /// Visual's text: vim adjusts neither end.
    pub is_visual: bool,
}

/// Bytes an operator acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    start: usize,
    end: usize,
    is_lines: bool,
}

fn is_multiline(text: &str, start: usize, end: usize) -> bool {
    text[start..end].contains('\n')
}

/// The bytes `reach` covers, as vim adjusts an operator's text.
fn span(text: &str, reach: Reach, is_delete: bool) -> Span {
    let (start, mut end, mut kind) = (reach.start, reach.end, reach.kind);
    let is_first_column = end == rows::line_start(text, end);
    if kind == Kind::Exclusive && !reach.is_fixed && is_first_column && is_multiline(text, start, end) {
        // An exclusive end in column one ends the line before.
        let before = Cursor::new(text, rows::line_end(text, end - 1));
        if Cursor::new(text, start).is_in_indent(0) {
            kind = Kind::Lines;
            end = before.start();
        } else if !before.is_line_empty() {
            (end, kind) = (before.last(), Kind::Inclusive);
        } else {
            end = before.at;
        }
    }
    if is_delete && !reach.is_visual && kind != Kind::Lines && is_multiline(text, start, end) {
        let past = if kind == Kind::Inclusive && !Cursor::new(text, end).is_at_end() {
            clusters::next(text, end)
        } else {
            end
        };
        let is_blank_after = text[past..rows::line_end(text, past)].chars().all(is_white);
        if is_blank_after && Cursor::new(text, start).is_in_indent(0) {
            kind = Kind::Lines;
        }
    }
    match kind {
        Kind::Lines => Span { start: rows::line_start(text, start), end: past_line(text, end), is_lines: true },
        Kind::Inclusive if !Cursor::new(text, end).is_at_end() => {
            Span { start, end: clusters::next(text, end), is_lines: false }
        }
        _ => Span { start, end, is_lines: false },
    }
}

/// Past the line end after `at`, else the text's end.
pub fn past_line(text: &str, at: usize) -> usize {
    let end = rows::line_break(text, at);
    if end < text.len() { end + 1 } else { end }
}

/// What a span keeps: lines each with a line end.
fn kept(text: &str, span: Span, newline: &str) -> String {
    let mut kept = text[span.start..span.end].to_string();
    if span.is_lines && !kept.ends_with('\n') {
        kept.push_str(newline);
    }
    kept
}

impl Vim {
    /// An operator over the text from the caret to `target`.
    pub(super) fn operate(&mut self, document: &mut Document, operator: Operator, target: Target) {
        let from = document.caret();
        let (start, end) = if target.at < from { (target.at, from) } else { (from, target.at) };
        let reach = Reach { start, end, kind: target.kind, is_fixed: target.is_fixed, is_visual: false };
        self.act(document, operator, reach);
    }

    /// An operator over `reach`.
    #[optimize(size)]
    pub(super) fn act(&mut self, document: &mut Document, operator: Operator, reach: Reach) {
        let span = span(document.text(), reach, operator == Operator::Delete);
        let is_empty = span.start == span.end && !span.is_lines;
        let newline = document.newline().as_str();
        if !is_empty {
            let text = kept(document.text(), span, newline);
            self.keep(text, span.is_lines);
        }
        if operator != Operator::Yank {
            document.put_caret(undo_caret(document.text(), reach, span, operator));
        }
        match operator {
            Operator::Yank => {
                document.put_caret(reach.start);
                settle(document, false);
            }
            Operator::Delete if !is_empty => {
                delete(document, span);
                self.changed();
            }
            Operator::Delete => settle(document, false),
            Operator::Change => {
                document.history.hold();
                let end = if span.is_lines {
                    rows::line_end(document.text(), span.end.saturating_sub(1).max(span.start))
                } else {
                    span.end
                };
                document.replace(span.start, end.max(span.start), "", Join::Alone);
                document.put_caret(span.start);
                self.enter_insert(1, false);
            }
        }
        self.want = Want::Here;
    }

    /// Insert mode, the change kept going for `.`.
    pub(super) fn enter_insert(&mut self, count: usize, opens_line: bool) {
        self.mode = VimMode::Insert;
        self.insert = super::insert::Insert::new(count, opens_line);
        self.changed();
    }

    /// `p` and `P`: the register after or before the caret.
    #[optimize(size)]
    pub(super) fn put(&mut self, document: &mut Document, after: bool) {
        let (text, caret, count) = (document.text(), document.caret(), self.pending.total());
        let room = document.most.saturating_sub(text.len());
        if self.register.text.is_empty() || self.register.text.len().saturating_mul(count) > room {
            return;
        }
        let block = self.register.text.repeat(count);
        let cursor = Cursor::new(text, caret);
        if self.register.is_lines {
            let end = rows::line_break(text, caret);
            let (at, put) = match (after, end < text.len()) {
                (false, _) => (cursor.start(), block),
                (true, true) => (end + 1, block),
                // A last line without a line end gains one first.
                (true, false) => {
                    let lines = block
                        .strip_suffix('\n')
                        .map_or(block.as_str(), |lines| lines.strip_suffix('\r').unwrap_or(lines));
                    (end, format!("{}{lines}", document.newline().as_str()))
                }
            };
            let first = at + if at == text.len() && after { document.newline().as_str().len() } else { 0 };
            if !document.replace(at, at, &put, Join::Alone) {
                return;
            }
            document.put_caret(Cursor::new(document.text(), first).first_shown());
        } else {
            let at = if after && !cursor.is_at_end() { clusters::next(text, caret) } else { caret };
            document.replace(at, at, &block, Join::Alone);
            // On the last character put, or the first of lines.
            let lands = if block.contains('\n') { at } else { clusters::previous(document.text(), at + block.len()) };
            document.put_caret(lands);
        }
        settle(document, false);
        self.changed();
    }

    /// `r`: the count's characters replaced, or one line break.
    #[optimize(size)]
    pub(super) fn replace_with(&mut self, document: &mut Document, character: char) {
        let count = self.pending.total();
        let (text, caret) = (document.text(), document.caret());
        let cursor = Cursor::new(text, caret);
        let mut end = caret;
        for _ in 0..count {
            if end >= cursor.end() {
                self.pending = super::Pending::default();
                return;
            }
            end = clusters::next(text, end);
        }
        if character == '\n' {
            let newline = document.newline().as_str();
            document.replace(caret, end, newline, Join::Alone);
        } else {
            let with: String = std::iter::repeat_n(character, count).collect();
            if document.replace(caret, end, &with, Join::Alone) {
                let after = caret + with.len();
                document.put_caret(clusters::previous(document.text(), after).max(caret));
            }
        }
        self.changed();
        self.pending = super::Pending::default();
    }
}

/// Where undo returns the caret, as vim saves it.
fn undo_caret(text: &str, reach: Reach, span: Span, operator: Operator) -> usize {
    // Changing lines, vim saves from the second line.
    let first_end = rows::line_break(text, span.start);
    if operator != Operator::Change || !span.is_lines || first_end + 1 >= span.end {
        return reach.start;
    }
    let column = reach.start - rows::line_start(text, reach.start);
    (first_end + 1 + column).min(rows::line_end(text, first_end + 1))
}

/// Deletes `span`; the caret where vim leaves it.
fn delete(document: &mut Document, span: Span) {
    let text = document.text();
    let mut start = span.start;
    // Without a last line end, take the one before.
    if span.is_lines && span.end == text.len() && !text.ends_with('\n') && start > 0 {
        start = rows::line_end(text, start - 1);
    }
    document.replace(start, span.end, "", Join::Alone);
    if span.is_lines {
        settle(document, false);
        let line = Cursor::new(document.text(), document.caret());
        document.put_caret(line.first_shown());
    }
    settle(document, false);
}

/// Where vim puts the caret after undo or redo.
pub fn after_history(text: &str, restored: &Restored) -> usize {
    let line_of = |at: usize| text[..at.min(text.len())].matches('\n').count();
    let (first, last) = (line_of(restored.first), line_of(restored.last));
    let line = restored.line;
    let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
    if line + 1 >= first && line <= last + 1 && line < starts.len() {
        let start = starts[line];
        let end = rows::line_end(text, start);
        return clusters::settle(text, (start + restored.column).min(end));
    }
    let start = starts.get(first).copied().unwrap_or_default();
    Cursor::new(text, start).first_shown()
}
