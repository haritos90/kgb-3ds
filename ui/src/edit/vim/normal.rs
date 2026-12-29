//! Normal mode: counts, operators, moves and commands.

use super::cursor::Cursor;
use super::motion::{self, Kind, Move, Target, Want};
use super::{Ask, Change, Document, MOST_COUNT, Operator, Pending, Vim, VimKey, operate, settle};
use crate::model::VimMode;

impl Vim {
    /// A key in Normal mode.
    pub(super) fn normal(&mut self, document: &mut Document, key: VimKey) -> Option<Ask> {
        if self.pending.prefix.is_some() {
            match key {
                VimKey::Char(character) => return self.normal_char(document, character),
                VimKey::NewLine if self.pending.prefix == Some('r') => self.replace_with(document, '\n'),
                _ => self.pending = Pending::default(),
            }
            return None;
        }
        match key {
            VimKey::Char(character) => return self.normal_char(document, character),
            VimKey::Move(motion) => self.moved(document, motion),
            VimKey::Backspace => self.motion(document, Move::LeftWrap),
            VimKey::Escape | VimKey::NewLine | VimKey::Delete => self.pending = Pending::default(),
        }
        None
    }

    #[optimize(size)]
    fn normal_char(&mut self, document: &mut Document, character: char) -> Option<Ask> {
        if let Some(prefix) = self.pending.prefix.take() {
            self.pending.keys.push(VimKey::Char(character));
            match prefix {
                'r' => self.replace_with(document, character),
                'g' if character == 'g' => self.motion(document, Move::Top),
                'i' | 'a' => self.object(document, prefix == 'a', character),
                _ => self.pending = Pending::default(),
            }
            return None;
        }
        if let Some(digit) = character.to_digit(10).filter(|digit| *digit > 0 || self.pending.has_count()) {
            let count =
                if self.pending.operator.is_some() { &mut self.pending.count_after } else { &mut self.pending.count };
            add_digit(count, digit);
            return None;
        }
        self.pending.keys.push(VimKey::Char(character));
        if let Some(motion) = char_move(character) {
            self.motion(document, motion);
            return None;
        }
        if let Some(operator) = Operator::of(character) {
            match self.pending.operator {
                None => self.pending.operator = Some(operator),
                Some(waiting) if waiting == operator => self.lines(document, operator),
                Some(_) => self.pending = Pending::default(),
            }
            return None;
        }
        match character {
            'i' | 'a' if self.pending.operator.is_some() => self.pending.prefix = Some(character),
            'g' => self.pending.prefix = Some('g'),
            'r' if self.pending.operator.is_none() => self.pending.prefix = Some('r'),
            '/' | '?' => self.open_line(character),
            'n' | 'N' => self.search_again(document, character == 'n'),
            _ if self.pending.operator.is_some() => self.pending = Pending::default(),
            _ => self.command(document, character),
        }
        None
    }

    /// A command that takes no move.
    #[optimize(size)]
    fn command(&mut self, document: &mut Document, character: char) {
        match character {
            'x' => self.operate_move(document, Operator::Delete, Move::Right),
            'D' => self.operate_move(document, Operator::Delete, Move::LineEnd),
            'C' => self.operate_move(document, Operator::Change, Move::LineEnd),
            'p' | 'P' => self.put(document, character == 'p'),
            '.' => self.repeat(document),
            'u' | 'U' => self.history(document, character == 'u'),
            'i' | 'a' | 'I' | 'A' | 'o' | 'O' => self.begin_insert(document, character),
            'R' => self.begin_replace(document),
            ':' => self.open_line(':'),
            'v' => self.begin_visual(document, VimMode::Visual),
            'V' => self.begin_visual(document, VimMode::VisualLine),
            _ => {}
        }
        self.pending = Pending::default();
    }

    /// `x`, `D` and `C`: an operator and move in one.
    fn operate_move(&mut self, document: &mut Document, operator: Operator, vim: Move) {
        self.pending.operator = Some(operator);
        let context = self.context();
        if let Some(target) = motion::apply(document.text(), document.caret(), vim, context) {
            self.operate(document, operator, target);
        }
    }

    /// `dd`, `cc` and `yy`: the count's lines from the caret's.
    #[optimize(size)]
    fn lines(&mut self, document: &mut Document, operator: Operator) {
        let mut line = Cursor::new(document.text(), document.caret());
        let mut is_short = false;
        for _ in 1..self.pending.total() {
            let Some(start) = line.next_line() else {
                is_short = true;
                break;
            };
            line.at = start;
        }
        // Only `dd` and `cc` refuse a count past the end.
        if is_short
            && operator != Operator::Yank
            && line.start() == Cursor::new(document.text(), document.caret()).start()
        {
            self.pending = Pending::default();
            return;
        }
        // `dd` and `cc` start from the last line's first letter.
        let at = if operator == Operator::Yank { line.at } else { line.first_shown() };
        let target = Target { at, kind: Kind::Lines, want: self.want, is_fixed: false };
        self.operate(document, operator, target);
        self.pending = Pending::default();
    }

    /// `u` and `U`, the count's times.
    fn history(&mut self, document: &mut Document, is_undo: bool) {
        for _ in 0..self.pending.total() {
            let restored = if is_undo { document.undo_step() } else { document.redo_step() };
            let Some(restored) = restored else { break };
            let at = operate::after_history(document.text(), &restored);
            document.put_caret(at);
            settle(document, false);
        }
        self.want = Want::Here;
    }

    /// `.`: the last change again; a count replaces its own.
    fn repeat(&mut self, document: &mut Document) {
        let Some(change) = self.repeat.clone() else { return };
        let given = self.pending.has_count().then(|| self.pending.total());
        // A Visual change keeps its own size and count.
        let count = if change.area.is_some() { change.count } else { given.or(change.count) };
        self.pending = Pending::default();
        self.is_replaying = true;
        if let Some(area) = change.area {
            self.select_area(document, area);
        }
        let digits = count.map_or_else(String::new, |count| count.to_string());
        for key in digits.chars().map(VimKey::Char).chain(change.keys.iter().copied()) {
            self.press(document, key, 0);
        }
        self.is_replaying = false;
        self.repeat = Some(Change { count, ..change });
    }
}

/// One more digit typed on a count.
pub(super) fn add_digit(count: &mut usize, digit: u32) {
    *count = count.saturating_mul(10).saturating_add(digit as usize).min(MOST_COUNT);
}

/// The move a key makes, if any.
pub(super) fn char_move(character: char) -> Option<Move> {
    Some(match character {
        'h' => Move::Left,
        'l' => Move::Right,
        ' ' => Move::RightWrap,
        'j' => Move::Down,
        'k' => Move::Up,
        'w' => Move::WordStart,
        'b' => Move::WordBack,
        'e' => Move::WordEnd,
        '0' => Move::LineStart,
        '^' => Move::FirstShown,
        '$' => Move::LineEnd,
        'G' => Move::Bottom,
        '{' => Move::ParagraphBack,
        '}' => Move::ParagraphForward,
        _ => return None,
    })
}
