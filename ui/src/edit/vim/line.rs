//! The line under the text: searches and ex commands.

use super::super::{Document, clusters};
use super::motion::{Kind, Target, Want};
use super::{Ask, Pending, Vim, VimKey, settle};
use crate::model::{VimBoard, VimMode, VimNote};

/// A line being typed after `/`, `?` or `:`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    lead: char,
    text: String,
}

/// The last search, for `n` and `N`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    text: String,
    is_forward: bool,
}

/// Longer searches or commands would not fit the key line.
pub const LINE_MOST_BYTES: usize = 256;

impl Vim {
    /// The line being typed, its lead first.
    pub fn command_line(&self) -> Option<String> {
        self.line.as_ref().map(|line| format!("{}{}", line.lead, line.text))
    }

    /// The open line's keys: `:` takes commands, else a search.
    pub(super) fn line_board(&self) -> Option<VimBoard> {
        self.line.as_ref().map(|line| if line.lead == ':' { VimBoard::Ex } else { VimBoard::Search })
    }

    /// Bytes the line and the last search hold.
    pub(super) fn line_bytes(&self) -> usize {
        let line = self.line.as_ref().map_or(0, |line| line.text.capacity());
        line + self.search.as_ref().map_or(0, |search| search.text.capacity())
    }

    /// Opens the line; what waits is kept for it.
    pub(super) fn open_line(&mut self, lead: char) {
        self.line = Some(Line { lead, text: String::new() });
    }

    /// A key while the line is open.
    #[optimize(size)]
    pub(super) fn line_key(&mut self, document: &mut Document, key: VimKey) -> Option<Ask> {
        let line = self.line.as_mut()?;
        self.pending.keys.push(key);
        match key {
            VimKey::Char(character) if line.text.len() + character.len_utf8() > LINE_MOST_BYTES => {
                self.pending.keys.pop();
            }
            VimKey::Char(character) => line.text.push(character),
            VimKey::Backspace if line.text.is_empty() => self.drop_line(),
            VimKey::Backspace => {
                let end = clusters::previous(&line.text, line.text.len());
                line.text.truncate(end);
            }
            VimKey::Escape => self.drop_line(),
            VimKey::NewLine => return self.run_line(document),
            VimKey::Move(_) | VimKey::Delete => {
                self.pending.keys.pop();
            }
        }
        None
    }

    fn drop_line(&mut self) {
        self.line = None;
        self.pending = Pending::default();
    }

    fn run_line(&mut self, document: &mut Document) -> Option<Ask> {
        let line = self.line.take()?;
        if line.lead == ':' {
            self.pending = Pending::default();
            return self.ex(&line.text);
        }
        let is_forward = line.lead == '/';
        // An empty search runs the last one again.
        if !line.text.is_empty() {
            self.search = Some(Search { text: line.text, is_forward });
        } else if let Some(search) = self.search.as_mut() {
            search.is_forward = is_forward;
        }
        self.search_again(document, true);
        None
    }

    /// `:w`, `:q`, `:wq` and `:q!`.
    fn ex(&mut self, command: &str) -> Option<Ask> {
        let ask = match command.trim() {
            "" => return None,
            "w" | "w!" => Ask::Save,
            "q" => Ask::Close,
            "wq" | "wq!" | "x" => Ask::SaveThenClose,
            "q!" => Ask::Discard,
            _ => {
                self.note = Some(VimNote::UnknownCommand);
                return None;
            }
        };
        Some(ask)
    }

    /// `n`, and `N` with `is_same` false: the last search again.
    #[optimize(size)]
    pub(super) fn search_again(&mut self, document: &mut Document, is_same: bool) {
        let Some(search) = self.search.clone() else {
            self.pending = Pending::default();
            return;
        };
        let is_forward = search.is_forward == is_same;
        let found = find(document.text(), document.caret(), &search.text, is_forward, self.pending.total());
        let Some(at) = found else {
            self.note = Some(VimNote::NotFound);
            self.pending = Pending::default();
            return;
        };
        let target = Target { at, kind: Kind::Exclusive, want: Want::Here, is_fixed: false };
        if let Some(operator) = self.pending.operator {
            self.operate(document, operator, target);
        } else {
            document.put_caret(at);
            settle(document, self.mode != VimMode::Normal);
            self.want = Want::Here;
        }
        self.pending = Pending::default();
    }
}

/// Where `pattern` starts in `text`, matches overlapping.
fn starts<'a>(text: &'a str, pattern: &'a str) -> impl Iterator<Item = usize> + 'a {
    let step = pattern.chars().next().map_or(1, char::len_utf8);
    let mut from = 0;
    std::iter::from_fn(move || {
        let found = from + text.get(from..)?.find(pattern)?;
        from = found + step;
        Some(found)
    })
}

/// The `count`th match of `pattern` from `from`, wrapping round.
fn find(text: &str, from: usize, pattern: &str, is_forward: bool, count: usize) -> Option<usize> {
    if pattern.is_empty() {
        return None;
    }
    let matches = starts(text, pattern).count();
    // Whole rounds come back to the same match.
    let further = count.saturating_sub(1).checked_rem(matches)?;
    let nth = if is_forward {
        starts(text, pattern).take_while(|start| *start <= from).count() + further
    } else {
        starts(text, pattern).take_while(|start| *start < from).count() + matches - 1 - further
    };
    starts(text, pattern).nth(nth % matches)
}
