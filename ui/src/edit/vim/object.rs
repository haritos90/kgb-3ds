//! Text objects: a word, a paragraph, quotes and brackets.

use super::super::{Document, clusters};
use super::cursor::{Cursor, Stepped, is_white};
use super::motion::{Kind, end_word, fwd_word};
use super::operate::Reach;
use super::{Pending, Vim};

impl Vim {
    /// `i` or `a`, then an object's key, for the operator.
    pub(super) fn object(&mut self, document: &mut Document, around: bool, character: char) {
        let found = self.find_object(document, around, character);
        if let (Some(reach), Some(operator)) = (found, self.pending.operator) {
            self.act(document, operator, reach);
        }
        self.pending = Pending::default();
    }

    /// The text an object's key names around the caret.
    #[optimize(size)]
    pub(super) fn find_object(&self, document: &Document, around: bool, character: char) -> Option<Reach> {
        let count = self.pending.total();
        let (text, at) = (document.text(), document.caret());
        match character {
            'w' => word(text, at, count, around),
            'p' => paragraph(text, at, count, around),
            '"' | '\'' => quote(text, at, around, character),
            '(' | ')' | 'b' => block(text, at, count, around, ('(', ')')),
            '[' | ']' => block(text, at, count, around, ('[', ']')),
            '{' | '}' | 'B' => block(text, at, count, around, ('{', '}')),
            _ => None,
        }
    }
}

fn reach(start: usize, end: usize, kind: Kind) -> Reach {
    Reach { start, end, kind, is_fixed: false, is_visual: false }
}

/// Back to where the caret's run of one class starts.
fn back_in_line(cursor: &mut Cursor) {
    let class = cursor.class(false);
    while cursor.at > cursor.start() {
        let here = cursor.at;
        cursor.dec();
        if cursor.class(false) != class {
            cursor.at = here;
            break;
        }
    }
}

/// `iw` and `aw`: words and the blanks between, by count.
fn word(text: &str, at: usize, count: usize, around: bool) -> Option<Reach> {
    let mut cursor = Cursor::new(text, at);
    back_in_line(&mut cursor);
    let mut start = cursor.at;
    let mut is_inclusive = true;
    let mut takes_white = false;
    if (cursor.class(false) == 0) == around {
        if !end_word(&mut cursor, 1, true, true) {
            return None;
        }
    } else {
        fwd_word(&mut cursor, 1, true);
        if cursor.at == cursor.start() {
            cursor.decl();
        } else {
            cursor.left();
        }
        takes_white = around;
    }
    for left in (1..count).rev() {
        is_inclusive = true;
        if cursor.incl() == Stepped::Stuck {
            return None;
        }
        if around == (cursor.class(false) == 0) {
            if !end_word(&mut cursor, 1, true, true) {
                return None;
            }
        } else {
            if !fwd_word(&mut cursor, 1, true) && left > 1 {
                return None;
            }
            is_inclusive = cursor.left();
        }
    }
    if takes_white && (cursor.class(false) != 0 || (cursor.at == cursor.start() && !is_inclusive)) {
        // No blank after the word: take the blank before it.
        let mut back = Cursor::new(text, start);
        if back.left() {
            back_in_line(&mut back);
            if back.class(false) == 0 && back.at > back.start() {
                start = back.at;
            }
        }
    }
    let kind = if is_inclusive { Kind::Inclusive } else { Kind::Exclusive };
    Some(reach(start, cursor.at, kind))
}

/// Every line's start, as vim counts lines.
fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    let mut line = Cursor::new(text, 0);
    while let Some(next) = line.next_line() {
        starts.push(next);
        line.at = next;
    }
    starts
}

/// `ip` and `ap`: a paragraph, or blank lines.
fn paragraph(text: &str, at: usize, count: usize, around: bool) -> Option<Reach> {
    let starts = line_starts(text);
    let is_white = |n: usize| Cursor::new(text, starts[n]).is_line_white();
    let last = starts.len() - 1;
    let mut first = starts.partition_point(|start| *start <= at) - 1;
    let white_in_front = is_white(first);
    while first > 0 && is_white(first - 1) == white_in_front {
        first -= 1;
    }
    // Vim starts a line before the paragraph and walks in.
    let mut end = first as isize - 1;
    if white_in_front {
        end = first as isize;
        while (end as usize) < last && is_white(end as usize + 1) {
            end += 1;
        }
    }
    let mut left = count - usize::from(!around && white_in_front);
    while left > 0 {
        left -= 1;
        if end == last as isize {
            return None;
        }
        let next = (end + 1) as usize;
        let is_blank_next = !around && is_white(next);
        if around || !is_blank_next {
            end += 1;
            while (end as usize) < last && !is_white(end as usize + 1) {
                end += 1;
            }
        }
        if left == 0 && white_in_front && around {
            break;
        }
        if around || is_blank_next {
            while (end as usize) < last && is_white(end as usize + 1) {
                end += 1;
            }
        }
    }
    let end = end.max(0) as usize;
    if !white_in_front && !is_white(end) && around {
        while first > 0 && is_white(first - 1) {
            first -= 1;
        }
    }
    Some(reach(starts[first], starts[end], Kind::Lines))
}

/// `Vip` on a run's first line takes the next runs.
pub fn extend_paragraph(text: &str, at: usize, count: usize, around: bool) -> Option<Reach> {
    let starts = line_starts(text);
    let is_white = |n: usize| Cursor::new(text, starts[n]).is_line_white();
    let last = starts.len() - 1;
    let first = starts.partition_point(|start| *start <= at) - 1;
    let mut end = first;
    for _ in 0..count {
        if end == last {
            return None;
        }
        let mut was_white = None;
        for _ in 0..2 {
            end += 1;
            let white = is_white(end);
            if was_white == Some(white) {
                end -= 1;
                break;
            }
            while end < last && is_white(end + 1) == white {
                end += 1;
            }
            if !around || end == last {
                break;
            }
            was_white = Some(white);
        }
    }
    Some(reach(starts[first], starts[end], Kind::Lines))
}

/// The next `quote` in `line` from `from`, skipping escaped ones.
fn next_quote(line: &str, from: usize, quote: char, skips_escaped: bool) -> Option<usize> {
    let mut chars = line[from..].char_indices();
    while let Some((i, character)) = chars.next() {
        if skips_escaped && character == '\\' {
            chars.next()?;
        } else if character == quote {
            return Some(from + i);
        }
    }
    None
}

/// The last unescaped `quote` before `from`.
fn previous_quote(line: &str, from: usize, quote: char) -> usize {
    let mut at = from;
    while at > 0 {
        at = line[..at].char_indices().next_back().map_or(0, |(i, _)| i);
        let escapes = line[..at].bytes().rev().take_while(|byte| *byte == b'\\').count();
        if escapes % 2 == 1 {
            at -= escapes;
        } else if line[at..].starts_with(quote) {
            break;
        }
    }
    at
}

/// `i"` and `a"`: quoted text on the caret's line.
fn quote(text: &str, at: usize, around: bool, quote: char) -> Option<Reach> {
    let cursor = Cursor::new(text, at);
    let base = cursor.start();
    let line = &text[base..cursor.end()];
    let column = at - base;
    let (mut start, mut end) = if line[column..].starts_with(quote) {
        // On a quote: counting from the start tells which.
        let mut start = 0;
        loop {
            start = next_quote(line, start, quote, false).filter(|start| *start <= column)?;
            let end = next_quote(line, start + 1, quote, true)?;
            if column <= end {
                break (start, end);
            }
            start = end + 1;
        }
    } else {
        let mut start = previous_quote(line, column, quote);
        if !line[start..].starts_with(quote) {
            start = next_quote(line, start, quote, false)?;
        }
        (start, next_quote(line, start + 1, quote, true)?)
    };
    if around {
        let blanks_after = line[end + 1..].chars().take_while(|character| is_white(*character)).count();
        if blanks_after > 0 {
            end += blanks_after;
        } else {
            start -= line[..start].chars().rev().take_while(|character| is_white(*character)).count();
        }
    } else {
        start += 1;
    }
    // Around takes the closing quote; inside stops before it.
    let end = if around { clusters::next(text, base + end) } else { base + end };
    Some(reach(base + start, end, Kind::Exclusive))
}

/// Whether backslashes escape the byte at `at`.
fn is_escaped(text: &str, at: usize) -> bool {
    text.as_bytes()[..at].iter().rev().take_while(|byte| **byte == b'\\').count() % 2 == 1
}

/// The first `find` in `places` no `other` matched first.
fn unmatched(text: &str, places: impl Iterator<Item = usize>, find: char, other: char) -> Option<usize> {
    let mut depth = 0usize;
    for at in places {
        let found = text.as_bytes()[at] as char;
        if (found != find && found != other) || is_escaped(text, at) {
            continue;
        }
        if found == other {
            depth += 1;
        } else if depth == 0 {
            return Some(at);
        } else {
            depth -= 1;
        }
    }
    None
}

/// The unmatched `open` before `from`.
fn open_before(text: &str, from: usize, (open, close): (char, char)) -> Option<usize> {
    unmatched(text, (0..from).rev(), open, close)
}

/// The next `open` after `from`, when none encloses.
fn open_after(text: &str, from: usize, (open, close): (char, char)) -> Option<usize> {
    unmatched(text, from + 1..text.len(), open, close)
}

/// The `close` matching the `open` at `from`.
fn close_after(text: &str, from: usize, (open, close): (char, char)) -> Option<usize> {
    unmatched(text, from + 1..text.len(), close, open)
}

/// `i(` and `a(`: the brackets round the caret, by count.
fn block(text: &str, at: usize, count: usize, around: bool, pair: (char, char)) -> Option<Reach> {
    let mut cursor = Cursor::new(text, at);
    if pair.0 == '{' {
        while cursor.is_in_indent(1) && cursor.inc() == Stepped::Within {}
    }
    if cursor.char() == Some(pair.0) {
        cursor.at += 1;
    }
    let search = if open_before(text, cursor.at, pair).is_some() { open_before } else { open_after };
    let mut start = None;
    for _ in 0..count {
        let Some(found) = search(text, cursor.at, pair) else { break };
        cursor.at = found;
        start = Some(found);
    }
    let start = start?;
    let mut end = Cursor::new(text, close_after(text, start, pair)?);
    let mut start = Cursor::new(text, start);
    let mut begins_line = false;
    if !around {
        start.incl();
        begins_line = end.at == end.start();
        end.decl();
        while end.is_in_indent(1) {
            begins_line = true;
            if end.decl() != Stepped::Within {
                break;
            }
        }
    }
    if begins_line {
        end.incl();
        return Some(reach(start.at, end.at, Kind::Exclusive));
    }
    if start.at <= end.at {
        return Some(reach(start.at, end.at, Kind::Inclusive));
    }
    Some(reach(start.at, start.at, Kind::Exclusive))
}
