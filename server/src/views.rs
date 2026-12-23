//! How lists were last viewed, kept across starts.

use std::io;

use crate::card::{self, dirs};
use crate::platform::Fs;
use crate::storage::VIEWS_FILE;

/// The most bytes read; each list takes a short line.
const MOST_BYTES: u64 = 16 << 10;
const DESCENDING: &str = "descending";

/// A list's line: its key, then `name=word` cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Line<'a>(&'a str);

impl<'a> Line<'a> {
    /// The key of its list.
    pub fn list(self) -> &'a str {
        self.0.split('\t').next().unwrap_or_default()
    }

    /// The word kept as `name`.
    pub fn word(self, name: &str) -> Option<&'a str> {
        let mut cells = self.0.split('\t').skip(1).filter_map(|cell| cell.split_once('='));
        cells.find(|(own, _)| *own == name).map(|(_, word)| word)
    }

    /// Whether the direction kept as `name` is Z to A.
    pub fn is_descending(self, name: &str) -> bool {
        self.word(name) == Some(DESCENDING)
    }
}

/// The word `is_descending` reads.
pub fn direction(is_descending: bool) -> &'static str {
    if is_descending { DESCENDING } else { "ascending" }
}

pub fn lines(text: &str) -> impl Iterator<Item = Line<'_>> {
    text.lines().map(Line)
}

/// The line of `list` in `text`, else an empty one.
pub fn line_of<'a>(text: &'a str, list: &str) -> Line<'a> {
    lines(text).find(|line| line.list() == list).unwrap_or_default()
}

/// Adds the line of `list` with its fit words.
pub fn push(text: &mut String, list: &str, words: &[(&str, &str)]) {
    text.push_str(list);
    for (name, word) in words {
        if !word.is_empty() && !word.contains(char::is_control) {
            text.extend(["\t", name, "=", word]);
        }
    }
    text.push('\n');
}

/// The card's lines; none when they fail to read.
pub fn read(fs: &dyn Fs) -> String {
    let bytes = card::read_kept(fs, VIEWS_FILE, MOST_BYTES).unwrap_or_default();
    String::from_utf8(bytes).unwrap_or_default()
}

pub fn write(fs: &dyn Fs, text: &str) -> io::Result<()> {
    card::ensure_dirs(fs, dirs::APP)?;
    card::write_whole(fs, VIEWS_FILE, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_keeps_its_words_and_skips_unfit_ones() {
        let mut text = String::new();
        push(
            &mut text,
            "homebrew",
            &[("sort", "stars"), ("category", ""), ("order", direction(true)), ("odd", "a\tb")],
        );
        push(&mut text, "games", &[("sort", "name"), ("order", direction(false)), ("genre", "a=b")]);
        assert_eq!(text, "homebrew\tsort=stars\torder=descending\ngames\tsort=name\torder=ascending\tgenre=a=b\n");
        let (homebrew, games) = (line_of(&text, "homebrew"), line_of(&text, "games"));
        assert_eq!(
            (homebrew.word("sort"), homebrew.word("category"), homebrew.word("odd")),
            (Some("stars"), None, None)
        );
        assert!(homebrew.is_descending("order") && !games.is_descending("order") && !games.is_descending("way"));
        assert_eq!(games.word("genre"), Some("a=b"));
        assert_eq!(line_of(&text, "sort"), Line::default());
        assert_eq!(lines(&text).map(Line::list).collect::<Vec<_>>(), ["homebrew", "games"]);
    }

    #[test]
    fn the_card_gives_back_what_was_written_and_nothing_for_bad_bytes() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/views");
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).unwrap();
        let fs = crate::host::HostFs::new(&root).unwrap();
        assert_eq!(read(&fs), "");
        write(&fs, "music\tview=albums\n").unwrap();
        assert_eq!(read(&fs), "music\tview=albums\n");
        write(&fs, &"x".repeat(MOST_BYTES as usize + 1)).unwrap();
        assert_eq!(read(&fs), "");
        card::write_whole(&fs, VIEWS_FILE, &[0xff, 0xfe]).unwrap();
        assert_eq!(read(&fs), "");
    }
}
