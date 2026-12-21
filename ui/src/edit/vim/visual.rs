//! Visual and Visual line: a selection the moves extend.

use std::ops::Range;

use super::super::{Document, clusters, rows};
use super::cursor::Cursor;
use super::motion::{Kind, Move};
use super::normal::char_move;
use super::object;
use super::operate::{self, Reach};
use super::{Operator, Pending, Vim, VimKey, settle};
use crate::model::VimMode;

/// How much a Visual change covered, for `.`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    is_lines: bool,
    lines: usize,
    /// On one line, columns covered; else the last line's column.
    columns: usize,
}

impl Vim {
    /// `v` or `V`: the selection starts at the caret.
    pub(super) fn begin_visual(&mut self, document: &Document, mode: VimMode) {
        self.mode = mode;
        self.anchor = document.caret();
        self.pending = Pending::default();
    }

    /// Where `v` or `V` was typed; none outside Visual.
    pub fn visual_start(&self) -> Option<usize> {
        matches!(self.mode, VimMode::Visual | VimMode::VisualLine).then_some(self.anchor)
    }

    /// The bytes selected, with a line end when taken.
    pub fn selected(&self, document: &Document) -> Option<Range<usize>> {
        self.visual_start()?;
        let reach = self.reach(document);
        let text = document.text();
        Some(match reach.kind {
            Kind::Lines => rows::line_start(text, reach.start)..operate::past_line(text, reach.end),
            Kind::Inclusive => reach.start..clusters::next(text, reach.end),
            Kind::Exclusive => reach.start..reach.end,
        })
    }

    /// The selection as an operator's text.
    fn reach(&self, document: &Document) -> Reach {
        let (caret, text) = (document.caret(), document.text());
        let (mut start, end) = if caret < self.anchor { (caret, self.anchor) } else { (self.anchor, caret) };
        let end_cursor = Cursor::new(text, end);
        if self.mode == VimMode::VisualLine {
            start = rows::line_start(text, start);
        }
        let (end, kind) = match self.mode {
            VimMode::VisualLine => (end, Kind::Lines),
            // On a line's end, the line end is taken too.
            _ if end_cursor.is_at_end() => (end_cursor.next_line().unwrap_or(end), Kind::Exclusive),
            _ => (end, Kind::Inclusive),
        };
        Reach { start, end, kind, is_fixed: true, is_visual: true }
    }

    pub(super) fn visual(&mut self, document: &mut Document, key: VimKey) {
        let character = match key {
            VimKey::Char(character) => character,
            VimKey::Move(motion) => return self.moved(document, motion),
            VimKey::Backspace => return self.motion(document, Move::LeftWrap),
            VimKey::Escape => return self.leave_visual(document),
            VimKey::NewLine | VimKey::Delete => {
                self.pending = Pending::default();
                return;
            }
        };
        if let Some(prefix) = self.pending.prefix.take() {
            match prefix {
                'g' if character == 'g' => self.motion(document, Move::Top),
                'i' | 'a' => self.select_object(document, prefix == 'a', character),
                _ => {}
            }
            self.pending = Pending::default();
            return;
        }
        if let Some(digit) = character.to_digit(10).filter(|digit| *digit > 0 || self.pending.has_count()) {
            self.pending.count =
                self.pending.count.saturating_mul(10).saturating_add(digit as usize).min(usize::from(u16::MAX));
            return;
        }
        if let Some(motion) = char_move(character) {
            return self.motion(document, motion);
        }
        let operator = match character {
            'x' => Some(Operator::Delete),
            _ => Operator::of(character),
        };
        if let Some(operator) = operator {
            return self.visual_operate(document, operator, character);
        }
        match character {
            'o' => {
                let caret = document.caret();
                document.put_caret(self.anchor);
                self.anchor = caret;
            }
            'v' | 'V' => {
                let mode = if character == 'v' { VimMode::Visual } else { VimMode::VisualLine };
                if self.mode == mode {
                    return self.leave_visual(document);
                }
                self.mode = mode;
            }
            '/' | '?' => return self.open_line(character),
            'n' | 'N' => return self.search_again(document, character == 'n'),
            'g' | 'i' | 'a' => {
                self.pending.prefix = Some(character);
                return;
            }
            _ => {}
        }
        self.pending = Pending::default();
    }

    fn leave_visual(&mut self, document: &mut Document) {
        self.mode = VimMode::Normal;
        self.pending = Pending::default();
        settle(document, false);
    }

    /// `d c y x` on the selection, kept for `.`.
    fn visual_operate(&mut self, document: &mut Document, operator: Operator, character: char) {
        let reach = self.reach(document);
        let area = self.area(document, reach);
        self.mode = VimMode::Normal;
        self.pending = Pending { keys: vec![VimKey::Char(character)], ..Pending::default() };
        self.act(document, operator, reach);
        if operator == Operator::Yank {
            return;
        }
        let change = match self.mode {
            VimMode::Insert | VimMode::Replace => self.change.as_mut(),
            _ => self.repeat.as_mut(),
        };
        if let Some(change) = change.filter(|_| !self.is_replaying) {
            change.area = Some(area);
        }
    }

    /// The selection's size, as vim keeps it for `.`.
    fn area(&self, document: &Document, reach: Reach) -> Area {
        let text = document.text();
        let lines = text[reach.start..reach.end].matches('\n').count() + 1;
        let (start, end) = (Cursor::new(text, reach.start), Cursor::new(text, document.caret().max(self.anchor)));
        let columns = if lines == 1 { end.column() + 1 - start.column() } else { end.column() + 1 };
        Area { is_lines: reach.kind == Kind::Lines, lines, columns }
    }

    /// `.` after a Visual change: the same size again.
    pub(super) fn select_area(&mut self, document: &mut Document, area: Area) {
        self.begin_visual(document, if area.is_lines { VimMode::VisualLine } else { VimMode::Visual });
        let mut line = Cursor::new(document.text(), document.caret());
        for _ in 1..area.lines {
            match line.next_line() {
                Some(next) => line.at = next,
                None => break,
            }
        }
        let column = if area.lines == 1 {
            Cursor::new(line.text, self.anchor).column() + area.columns - 1
        } else {
            area.columns - 1
        };
        let at = Cursor::new(line.text, line.start()).at_column(column);
        document.put_caret(clusters::settle(document.text(), at));
    }

    /// `iw`, `ip` and the rest on a one-place selection.
    fn select_object(&mut self, document: &mut Document, around: bool, character: char) {
        if document.caret() != self.anchor {
            return;
        }
        let Some(mut reach) = self.find_object(document, around, character) else { return };
        let text = document.text();
        let is_first_line = rows::line_start(text, reach.start) == rows::line_start(text, self.anchor);
        if self.mode == VimMode::VisualLine && character == 'p' && is_first_line {
            let count = self.pending.total();
            let Some(runs) = object::extend_paragraph(text, self.anchor, count, around) else { return };
            reach = runs;
        }
        self.anchor = reach.start;
        let end = match reach.kind {
            Kind::Lines => {
                self.mode = VimMode::VisualLine;
                reach.end
            }
            Kind::Inclusive => reach.end,
            Kind::Exclusive => clusters::previous(text, reach.end).max(reach.start),
        };
        document.put_caret(end);
    }
}
