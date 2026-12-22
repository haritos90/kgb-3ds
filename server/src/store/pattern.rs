//! File name patterns of download scripts, a small regular language.

use std::cell::Cell;
use std::io;

use crate::failure::Failure;

/// The longest pattern read, in bytes.
pub const MOST_PATTERN_BYTES: usize = 128;
/// Looks at a letter that one name may take.
const MOST_LOOKS: u32 = 100_000;
/// Letters that mean more than themselves, unless escaped.
const SPECIAL: &str = "\\^$.|?*+()[]{}";
/// What `\s` stands for.
const SPACES: [char; 6] = [' ', '\t', '\n', '\r', '\u{b}', '\u{c}'];

/// Letters one place of a pattern takes.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Letters {
    /// Any but a line break.
    Any,
    One(char),
    Set {
        is_negated: bool,
        /// First and last of each run.
        runs: Vec<(char, char)>,
    },
}

impl Letters {
    fn take(&self, letter: char) -> bool {
        match self {
            Letters::Any => !matches!(letter, '\n' | '\r'),
            Letters::One(wanted) => letter == *wanted,
            Letters::Set { is_negated, runs } => {
                runs.iter().any(|(first, last)| (*first..=*last).contains(&letter)) != *is_negated
            }
        }
    }
}

/// One place of a pattern, and how often it repeats.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Piece {
    letters: Letters,
    /// Whether it must be there.
    is_needed: bool,
    /// Whether it takes as many letters as it can.
    is_repeated: bool,
}

/// A pattern that this console can match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    pieces: Vec<Piece>,
    /// Matches only from the start of a name.
    is_at_start: bool,
    /// Matches only up to the end of a name.
    is_at_end: bool,
}

/// A repeated piece's hold on a name, longest first.
struct Hold {
    piece: usize,
    least: usize,
    end: usize,
}

/// Looks at letters that a run may still take.
#[derive(Debug)]
pub struct Looks(Cell<u32>);

impl Looks {
    pub fn of(most: u32) -> Looks {
        Looks(Cell::new(most))
    }

    /// Takes `count` of them; false when fewer are left.
    fn take(&self, count: u32) -> bool {
        let left = self.0.get().checked_sub(count);
        self.0.set(left.unwrap_or(0));
        left.is_some()
    }
}

/// Counts one name's looks; past the most, it fails.
struct Count<'a> {
    name: u32,
    run: &'a Looks,
}

impl Count<'_> {
    fn add(&mut self, count: usize) -> io::Result<()> {
        let count = u32::try_from(count).unwrap_or(u32::MAX);
        self.name = self.name.saturating_add(count);
        if !self.run.take(count) {
            return Err(Failure::ScriptLooks.io(io::ErrorKind::InvalidInput));
        }
        if self.name > MOST_LOOKS { Err(Failure::ScriptPattern.io(io::ErrorKind::InvalidInput)) } else { Ok(()) }
    }
}

/// The runs a class escape such as `\d` stands for.
fn class(letter: char) -> Option<Vec<(char, char)>> {
    match letter {
        'd' => Some(vec![('0', '9')]),
        'w' => Some(vec![('0', '9'), ('A', 'Z'), ('_', '_'), ('a', 'z')]),
        's' => Some(SPACES.iter().map(|space| (*space, *space)).collect()),
        _ => None,
    }
}

/// The set in `letters`, after its `[`, through its `]`.
fn set(letters: &mut std::str::Chars<'_>) -> Option<Letters> {
    let is_negated = letters.as_str().starts_with('^');
    if is_negated {
        letters.next();
    }
    let mut runs = Vec::new();
    loop {
        let first = match letters.next()? {
            ']' => break,
            // Named classes, such as `[:alpha:]`, stay out.
            '[' => return None,
            '\\' => match letters.next()? {
                escaped if class(escaped).is_some() => {
                    runs.extend(class(escaped)?);
                    continue;
                }
                escaped if escaped.is_ascii_punctuation() => escaped,
                _ => return None,
            },
            letter => letter,
        };
        let rest = letters.as_str();
        let last = match rest.strip_prefix('-') {
            Some(after) if !after.starts_with(']') => {
                *letters = after.chars();
                letters.next().filter(|last| !matches!(last, '[' | '\\') && first <= *last)?
            }
            _ => first,
        };
        runs.push((first, last));
    }
    (!runs.is_empty()).then_some(Letters::Set { is_negated, runs })
}

impl Pattern {
    /// None when `text` asks more than this can match.
    pub fn parse(text: &str) -> Option<Pattern> {
        if text.len() > MOST_PATTERN_BYTES {
            return None;
        }
        let (is_at_start, text) = text.strip_prefix('^').map_or((false, text), |rest| (true, rest));
        let mut letters = text.chars();
        let mut pieces = Vec::new();
        let mut is_at_end = false;
        while let Some(letter) = letters.next() {
            let letters_taken = match letter {
                '$' if letters.as_str().is_empty() => {
                    is_at_end = true;
                    break;
                }
                '.' => Letters::Any,
                '[' => set(&mut letters)?,
                '\\' => match letters.next()? {
                    escaped if escaped.is_ascii_punctuation() => Letters::One(escaped),
                    escaped => Letters::Set { is_negated: false, runs: class(escaped)? },
                },
                letter if SPECIAL.contains(letter) => return None,
                letter => Letters::One(letter),
            };
            let (is_needed, is_repeated) = match letters.as_str().chars().next() {
                Some('*') => (false, true),
                Some('+') => (true, true),
                Some('?') => (false, false),
                _ => {
                    pieces.push(Piece { letters: letters_taken, is_needed: true, is_repeated: false });
                    continue;
                }
            };
            letters.next();
            pieces.push(Piece { letters: letters_taken, is_needed, is_repeated });
        }
        Some(Pattern { pieces, is_at_start, is_at_end })
    }

    /// What it keeps in memory: its places and their runs.
    pub fn parts(&self) -> usize {
        let runs = |piece: &Piece| if let Letters::Set { runs, .. } = &piece.letters { runs.len() } else { 0 };
        self.pieces.iter().map(|piece| 1 + runs(piece)).sum()
    }

    /// What follows the first match in `name`, if one exists.
    pub fn after<'a>(&self, name: &'a str, run: &Looks) -> io::Result<Option<&'a str>> {
        let mut looks = Count { name: 0, run };
        let starts = name.char_indices().map(|(at, _)| at).chain([name.len()]);
        for start in starts.take(if self.is_at_start { 1 } else { usize::MAX }) {
            if let Some(end) = self.end_from(name, start, self.is_at_end, &mut looks)? {
                return Ok(Some(&name[end..]));
            }
        }
        Ok(None)
    }

    /// Whether it matches the whole of `name`.
    pub fn is_whole(&self, name: &str, run: &Looks) -> io::Result<bool> {
        Ok(self.end_from(name, 0, true, &mut Count { name: 0, run })?.is_some())
    }

    /// Where a match from `start` ends; repeats try longest first.
    fn end_from(&self, name: &str, start: usize, needs_end: bool, looks: &mut Count<'_>) -> io::Result<Option<usize>> {
        let mut holds: Vec<Hold> = Vec::new();
        let (mut at, mut next) = (start, 0);
        loop {
            looks.add(1)?;
            let is_held = match self.pieces.get(next) {
                None if !needs_end || at == name.len() => return Ok(Some(at)),
                None => false,
                Some(piece) => {
                    let most = if piece.is_repeated { usize::MAX } else { 1 };
                    let taken = name[at..].chars().take(most).take_while(|letter| piece.letters.take(*letter));
                    let (count, bytes) =
                        taken.fold((0, 0), |(count, bytes), letter| (count + 1, bytes + letter.len_utf8()));
                    looks.add(count)?;
                    let first = name[at..].chars().next().map_or(0, char::len_utf8);
                    let least = at + if piece.is_needed { first } else { 0 };
                    let is_held = count > 0 || !piece.is_needed;
                    if is_held {
                        at += bytes;
                        holds.push(Hold { piece: next, least, end: at });
                        next += 1;
                    }
                    is_held
                }
            };
            if is_held {
                continue;
            }
            // Back to the last piece that can give one up.
            while holds.last().is_some_and(|hold| hold.end == hold.least) {
                holds.pop();
            }
            let Some(hold) = holds.last_mut() else { return Ok(None) };
            hold.end = name.floor_char_boundary(hold.end - 1);
            (at, next) = (hold.end, hold.piece + 1);
        }
    }
}

#[cfg(test)]
mod tests;
