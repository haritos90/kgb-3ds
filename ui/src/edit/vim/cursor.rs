//! Lines and places as vim walks them.

use super::super::{clusters, rows};

/// Columns between tab stops, as vim's default.
const TAB_STOP: usize = 8;

/// Where one step of `inc` or `dec` went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stepped {
    Within,
    /// Forward onto the line's end, past its last character.
    OntoEnd,
    /// Across a line end.
    Across,
    /// At the file's end or start: nowhere.
    Stuck,
}

/// A place in a text, with vim's steps between places.
#[derive(Clone, Copy, Debug)]
pub struct Cursor<'a> {
    pub text: &'a str,
    pub at: usize,
    /// The start and break of a line it stood in.
    line: (usize, usize),
}

/// Where the line holding byte `at` starts and breaks.
fn line_at(text: &str, at: usize) -> (usize, usize) {
    (rows::line_start(text, at), rows::line_break(text, at))
}

impl<'a> Cursor<'a> {
    pub fn new(text: &'a str, at: usize) -> Cursor<'a> {
        Cursor { text, at, line: line_at(text, at) }
    }

    /// Its line; a step within one reads no text.
    fn line(&self) -> (usize, usize) {
        let (start, stop) = self.line;
        if (start..=stop).contains(&self.at) { self.line } else { line_at(self.text, self.at) }
    }

    fn step_to(&mut self, at: usize) {
        self.at = at;
        self.line = self.line();
    }

    pub fn start(&self) -> usize {
        self.line().0
    }

    /// Where the line's characters end, before its break.
    pub fn end(&self) -> usize {
        rows::line_end(self.text, self.line().1)
    }

    pub fn is_at_end(&self) -> bool {
        self.at >= self.end()
    }

    pub fn is_line_empty(&self) -> bool {
        self.start() == self.end()
    }

    /// Only blanks, or nothing.
    pub fn is_line_white(&self) -> bool {
        self.text[self.start()..self.end()].chars().all(is_white)
    }

    /// The next line's start; none past the last line.
    pub fn next_line(&self) -> Option<usize> {
        let at = self.line().1 + 1;
        (at < self.text.len()).then_some(at)
    }

    pub fn previous_line(&self) -> Option<usize> {
        let start = self.start();
        (start > 0).then(|| rows::line_start(self.text, start - 1))
    }

    /// The character here; none on a line's end.
    pub fn char(&self) -> Option<char> {
        if self.is_at_end() { None } else { self.text[self.at..].chars().next() }
    }

    /// The line's last character, or its start when empty.
    pub fn last(&self) -> usize {
        let (start, end) = (self.start(), self.end());
        if end > start { clusters::previous(self.text, end).max(start) } else { start }
    }

    /// One place on; onto the line's end, then across it.
    pub fn inc(&mut self) -> Stepped {
        if !self.is_at_end() {
            self.at = clusters::next(self.text, self.at);
            return if self.is_at_end() { Stepped::OntoEnd } else { Stepped::Within };
        }
        match self.next_line() {
            Some(at) => {
                self.step_to(at);
                Stepped::Across
            }
            None => Stepped::Stuck,
        }
    }

    /// One place back, onto a line end before a line.
    pub fn dec(&mut self) -> Stepped {
        if self.at > self.start() {
            self.at = clusters::previous(self.text, self.at).max(self.start());
            return Stepped::Within;
        }
        match self.previous_line() {
            Some(at) => {
                self.step_to(rows::line_end(self.text, at));
                Stepped::Across
            }
            None => Stepped::Stuck,
        }
    }

    /// Like `inc`, but past a non-empty line's end too.
    pub fn incl(&mut self) -> Stepped {
        let stepped = self.inc();
        if stepped != Stepped::Within && stepped != Stepped::Stuck && self.at > self.start() {
            return self.inc();
        }
        stepped
    }

    /// Like `dec`, but past a non-empty line's end too.
    pub fn decl(&mut self) -> Stepped {
        let stepped = self.dec();
        if stepped == Stepped::Across && self.at > self.start() {
            return self.dec();
        }
        stepped
    }

    /// One place left within the line; false at its start.
    pub fn left(&mut self) -> bool {
        self.at > self.start() && self.dec() == Stepped::Within
    }

    /// The word class here: blank, mark, word, or script.
    pub fn class(&self, big: bool) -> u32 {
        let class = self.char().map_or(0, char_class);
        if big && class != 0 { 1 } else { class }
    }

    /// The first character not blank, else the last.
    pub fn first_shown(&self) -> usize {
        let mut at = self.start();
        while self.text[at..self.end()].chars().next().is_some_and(is_white) {
            let next = clusters::next(self.text, at);
            if next >= self.end() {
                break;
            }
            at = next;
        }
        at
    }

    /// Whether only blanks stand before this place, and `extra` beyond.
    pub fn is_in_indent(&self, extra: usize) -> bool {
        let line = &self.text[self.start()..self.end()];
        let blanks = line.bytes().take_while(|byte| *byte == b' ' || *byte == b'\t').count();
        blanks >= self.at - self.start() + extra
    }

    /// The column this place starts at, tabs to their stops.
    pub fn column(&self) -> usize {
        columns(&self.text[self.start()..self.at])
    }

    /// The column shown: a tab's last, else its first.
    pub fn shown_column(&self) -> usize {
        let start = self.column();
        if self.char() == Some('\t') { start + TAB_STOP - 1 - start % TAB_STOP } else { start }
    }

    /// The place covering `column`; past it, the line's end.
    pub fn at_column(&self, column: usize) -> usize {
        let (mut at, end) = (self.start(), self.end());
        let mut reached = 0;
        while at < end {
            let next = clusters::next(self.text, at);
            reached = advance(reached, &self.text[at..next]);
            if reached > column {
                return at;
            }
            at = next;
        }
        at
    }
}

pub fn is_white(character: char) -> bool {
    character == ' ' || character == '\t'
}

/// Columns `text` takes from a line's start.
pub fn columns(text: &str) -> usize {
    advance(0, text)
}

/// The column after `piece`, drawn from `column`.
fn advance(column: usize, piece: &str) -> usize {
    piece.chars().fold(column, |column, character| match character {
        '\t' => column + TAB_STOP - column % TAB_STOP,
        _ => column + cells(character),
    })
}

/// Cells a character takes on a terminal.
fn cells(character: char) -> usize {
    let code = character as u32;
    let is_wide = WIDE.iter().any(|&(first, last)| (first..=last).contains(&code));
    if clusters::is_mark(character) {
        0
    } else if is_wide {
        2
    } else {
        1
    }
}

/// Characters drawn two cells wide: CJK, Hangul, full width, emoji.
const WIDE: [(u32, u32); 8] = [
    (0x1100, 0x115F),
    (0x2E80, 0x303E),
    (0x3041, 0x33FF),
    (0x3400, 0x4DBF),
    (0x4E00, 0x9FFF),
    (0xAC00, 0xD7A3),
    (0xFF01, 0xFF60),
    (0x1F300, 0x1FAFF),
];

/// Ranges of one class past Latin-1, as vim counts words.
const CLASSES: [(u32, u32, u32); 14] = [
    (0x2000, 0x200B, 0),
    (0x200C, 0x2027, 1),
    (0x2028, 0x2029, 0),
    (0x202A, 0x202E, 1),
    (0x202F, 0x202F, 0),
    (0x2030, 0x205E, 1),
    (0x205F, 0x205F, 0),
    (0x2060, 0x27FF, 1),
    (0x3000, 0x3000, 0),
    (0x3001, 0x3020, 1),
    (0x3040, 0x309F, 0x3040),
    (0x30A0, 0x30FF, 0x30A0),
    (0x3300, 0x9FFF, 0x4E00),
    (0xAC00, 0xD7A3, 0xAC00),
];

fn char_class(character: char) -> u32 {
    let code = character as u32;
    match code {
        0x20 | 0x09 | 0xA0 => 0,
        _ if code < 0x80 => {
            if character.is_ascii_alphanumeric() || character == '_' {
                2
            } else {
                1
            }
        }
        _ if code < 0xC0 => 1,
        _ if code < 0x100 => 2,
        0x1F000..=0x1FAFF => 3,
        _ => CLASSES.iter().find(|&&(first, last, _)| (first..=last).contains(&code)).map_or(2, |&(_, _, class)| class),
    }
}
