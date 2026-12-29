//! Where each vim move goes, and what it covers.

use super::Operator;
use super::cursor::{Cursor, Stepped, is_white};

/// A vim move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// `h`, and the D-pad left.
    Left,
    /// `l`, and the D-pad right.
    Right,
    /// Backspace: left, then up a line at its start.
    LeftWrap,
    /// Space: right, then down a line at its end.
    RightWrap,
    Down,
    Up,
    WordStart,
    WordBack,
    WordEnd,
    LineStart,
    FirstShown,
    LineEnd,
    /// `gg`: line one, or the count's.
    Top,
    /// `G`: the last line, or the count's.
    Bottom,
    ParagraphBack,
    ParagraphForward,
}

/// How much text a move covers for an operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Up to the caret, not on it.
    Exclusive,
    /// Up to the caret and its character.
    Inclusive,
    /// Whole lines.
    Lines,
}

/// The column up and down keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// Taken from the caret when next needed.
    Here,
    Column(usize),
    /// The line's end, after `$`.
    End,
}

/// Where a move went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub at: usize,
    pub kind: Kind,
    pub want: Want,
    /// Keeps an exclusive end in the first column.
    pub is_fixed: bool,
}

/// What a move needs beyond the text and caret.
#[derive(Clone, Copy, Debug)]
pub struct Context {
    pub count: usize,
    pub has_count: bool,
    /// The operator waiting for the move.
    pub operator: Option<Operator>,
    /// The caret may stand on a line's end.
    pub has_end: bool,
    pub is_visual: bool,
    pub want: Want,
}

impl Context {
    fn is_operand(&self) -> bool {
        self.operator.is_some()
    }

    /// `d` or `c` waits: Backspace takes the line end before.
    fn is_delete_or_change(&self) -> bool {
        matches!(self.operator, Some(Operator::Delete | Operator::Change))
    }
}

fn target(at: usize, kind: Kind, want: Want) -> Target {
    Target { at, kind, want, is_fixed: false }
}

/// Where `motion` goes from `at`; none when it cannot move.
#[optimize(size)]
pub fn apply(text: &str, at: usize, motion: Move, context: Context) -> Option<Target> {
    let cursor = Cursor::new(text, at);
    match motion {
        Move::Left | Move::LeftWrap => left(cursor, motion == Move::LeftWrap, context),
        Move::Right | Move::RightWrap => right(cursor, motion == Move::RightWrap, context),
        Move::Down | Move::Up => lines(cursor, motion == Move::Down, context),
        Move::WordStart
            if context.operator == Some(Operator::Change)
                && cursor.char().is_some_and(|character| !is_white(character)) =>
        {
            Some(word_end(cursor, true, context))
        }
        Move::WordStart => Some(word_start(cursor, context)),
        Move::WordBack => {
            let mut cursor = cursor;
            let is_done = back_word(&mut cursor, context.count);
            (is_done || !context.is_operand()).then(|| target(cursor.at, Kind::Exclusive, Want::Here))
        }
        Move::WordEnd => Some(word_end(cursor, false, context)),
        Move::LineStart => Some(target(cursor.start(), Kind::Exclusive, Want::Here)),
        Move::FirstShown => Some(target(cursor.first_shown(), Kind::Exclusive, Want::Here)),
        Move::LineEnd => line_end(cursor, context),
        Move::Top | Move::Bottom => Some(file_line(cursor.text, motion == Move::Top, context)),
        Move::ParagraphBack | Move::ParagraphForward => {
            paragraph(cursor, motion == Move::ParagraphForward, context.count)
        }
    }
}

fn left(mut cursor: Cursor, wraps: bool, context: Context) -> Option<Target> {
    let mut is_fixed = false;
    for n in 0..context.count {
        if cursor.left() {
            continue;
        }
        let Some(previous) = cursor.previous_line().filter(|_| wraps) else {
            if n == 0 && !context.is_operand() {
                return None;
            }
            break;
        };
        cursor.at = Cursor::new(cursor.text, previous).last();
        // Deleting the break before the first character.
        if context.is_delete_or_change() && !cursor.is_line_empty() && !cursor.is_at_end() {
            cursor.at = super::super::clusters::next(cursor.text, cursor.at);
            is_fixed = true;
        }
    }
    Some(Target { at: cursor.at, kind: Kind::Exclusive, want: Want::Here, is_fixed })
}

fn right(mut cursor: Cursor, wraps: bool, context: Context) -> Option<Target> {
    let mut kind = Kind::Exclusive;
    for n in 0..context.count {
        let next = super::super::clusters::next(cursor.text, cursor.at);
        let can_step = if context.has_end { !cursor.is_at_end() } else { next < cursor.end() };
        if can_step {
            cursor.at = next;
            continue;
        }
        if wraps && cursor.next_line().is_some() {
            if context.is_operand() && kind == Kind::Exclusive && !cursor.is_line_empty() {
                kind = Kind::Inclusive;
            } else {
                cursor.at = cursor.next_line().unwrap_or(cursor.at);
                kind = Kind::Exclusive;
            }
            continue;
        }
        if !context.is_operand() {
            if n == 0 {
                return None;
            }
        } else if !cursor.is_line_empty() {
            kind = Kind::Inclusive;
        }
        break;
    }
    Some(target(cursor.at, kind, Want::Here))
}

/// `j` and `k`: whole lines, keeping the wanted column.
fn lines(cursor: Cursor, is_down: bool, context: Context) -> Option<Target> {
    let mut line = cursor;
    for n in 0..context.count {
        let next = if is_down { line.next_line() } else { line.previous_line() };
        match next {
            Some(start) => line.at = start,
            None if n == 0 => return None,
            None => break,
        }
    }
    let want = resolved(cursor, context.want);
    Some(target(column_in(line, want, context.has_end), Kind::Lines, want))
}

/// `want`, a column taken from the caret when not kept.
pub fn resolved(cursor: Cursor, want: Want) -> Want {
    if want == Want::Here { Want::Column(cursor.shown_column()) } else { want }
}

/// The place in `line` for `want`; its end if allowed.
pub fn column_in(line: Cursor, want: Want, has_end: bool) -> usize {
    let at = match want {
        Want::Column(column) => line.at_column(column),
        Want::Here | Want::End => line.end(),
    };
    let cursor = Cursor::new(line.text, at);
    if cursor.is_at_end() && !has_end { cursor.last() } else { at }
}

fn line_end(cursor: Cursor, context: Context) -> Option<Target> {
    let mut line = cursor;
    for n in 1..context.count {
        match line.next_line() {
            Some(start) => line.at = start,
            None if n == 1 => return None,
            None => break,
        }
    }
    Some(target(column_in(line, Want::End, context.has_end), Kind::Inclusive, Want::End))
}

/// `gg` and `G`: a line's first shown character, whole lines.
fn file_line(text: &str, is_top: bool, context: Context) -> Target {
    let mut line = Cursor::new(text, 0);
    let wanted = if context.has_count {
        context.count
    } else if is_top {
        1
    } else {
        usize::MAX
    };
    for _ in 1..wanted {
        match line.next_line() {
            Some(start) => line.at = start,
            None => break,
        }
    }
    target(line.first_shown(), Kind::Lines, Want::Here)
}

/// `{` and `}`: the next empty line, or the end.
fn paragraph(cursor: Cursor, is_forward: bool, count: usize) -> Option<Target> {
    let mut line = Cursor::new(cursor.text, cursor.start());
    for left in (0..count).rev() {
        let mut was_shown = false;
        let mut is_first = true;
        loop {
            if !line.is_line_empty() {
                was_shown = true;
            }
            if !is_first && was_shown && line.is_line_empty() {
                break;
            }
            let next = if is_forward { line.next_line() } else { line.previous_line() };
            match next {
                Some(start) => line.at = start,
                None if left > 0 => return None,
                None => break,
            }
            is_first = false;
        }
    }
    let is_last = line.next_line().is_none();
    if is_forward && is_last && !line.is_line_empty() {
        return Some(target(line.last(), Kind::Inclusive, Want::Here));
    }
    Some(target(line.start(), Kind::Exclusive, Want::Here))
}

/// `w`: the next word; operators stop at line ends.
fn word_start(mut cursor: Cursor, context: Context) -> Target {
    let start = cursor.at;
    fwd_word(&mut cursor, context.count, context.is_operand());
    off_end(cursor, start, Kind::Exclusive, context)
}

/// `e`, and `cw` on a word: a word's end.
fn word_end(mut cursor: Cursor, stop: bool, context: Context) -> Target {
    let start = cursor.at;
    end_word(&mut cursor, context.count, stop, false);
    off_end(cursor, start, Kind::Inclusive, context)
}

/// A word move past a line steps back onto it.
fn off_end(cursor: Cursor, start: usize, kind: Kind, context: Context) -> Target {
    if cursor.at > start && cursor.is_at_end() && cursor.at > cursor.start() && !context.is_visual {
        return target(cursor.last(), Kind::Inclusive, Want::Here);
    }
    target(cursor.at, kind, Want::Here)
}

/// Vim's forward word walk; false at the file's end.
pub fn fwd_word(cursor: &mut Cursor, count: usize, stops_at_end: bool) -> bool {
    for left in (0..count).rev() {
        let class = cursor.class(false);
        let is_last_line = cursor.next_line().is_none();
        let stepped = cursor.inc();
        if stepped == Stepped::Stuck || (stepped != Stepped::Within && is_last_line) {
            return false;
        }
        let is_done =
            |stepped: Stepped| stepped == Stepped::Stuck || (stepped != Stepped::Within && stops_at_end && left == 0);
        if is_done(stepped) {
            return true;
        }
        if class != 0 {
            while cursor.class(false) == class {
                if is_done(cursor.inc()) {
                    return true;
                }
            }
        }
        while cursor.class(false) == 0 {
            if cursor.is_line_empty() {
                break;
            }
            if is_done(cursor.inc()) {
                return true;
            }
        }
    }
    true
}

/// Vim's backward word walk; false at the file's start.
pub fn back_word(cursor: &mut Cursor, count: usize) -> bool {
    'words: for _ in 0..count {
        if cursor.dec() == Stepped::Stuck {
            return false;
        }
        while cursor.class(false) == 0 {
            if cursor.is_line_empty() {
                continue 'words;
            }
            if cursor.dec() == Stepped::Stuck {
                return true;
            }
        }
        let class = cursor.class(false);
        while cursor.class(false) == class {
            if cursor.dec() == Stepped::Stuck {
                return true;
            }
        }
        cursor.inc();
    }
    true
}

/// To a word's end; `stop` keeps this word.
pub fn end_word(cursor: &mut Cursor, count: usize, stop: bool, stops_on_empty: bool) -> bool {
    let mut stop = stop;
    'words: for _ in 0..count {
        let class = cursor.class(false);
        if cursor.inc() == Stepped::Stuck {
            return false;
        }
        if cursor.class(false) == class && class != 0 {
            if !skip(cursor, class) {
                return false;
            }
        } else if !stop || class == 0 {
            while cursor.class(false) == 0 {
                if stops_on_empty && cursor.is_line_empty() {
                    stop = false;
                    continue 'words;
                }
                if cursor.inc() == Stepped::Stuck {
                    return false;
                }
            }
            if !skip(cursor, cursor.class(false)) {
                return false;
            }
        }
        cursor.dec();
        stop = false;
    }
    true
}

/// Steps over places of `class`; false at the file's end.
fn skip(cursor: &mut Cursor, class: u32) -> bool {
    while cursor.class(false) == class {
        if cursor.inc() == Stepped::Stuck {
            return false;
        }
    }
    true
}
