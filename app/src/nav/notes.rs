//! Release notes in the reader, after updates and from System.

use server::changes::{self, Section};
use ui::Label;
use ui::lang::capitalized;
use ui::model::{Bottom, BottomScreen, Key, ReaderSize, Release, Scroll, Status, Tab, Top, TopScreen};
use ui::screens::{NoteText, Paragraph, paragraphs};

use super::Keys;
use super::reader::{self, Outcome};

use crate::language;

/// Any face button closes the release notes.
const CLOSES: &[Key] = &[Key::A, Key::B, Key::X, Key::Y];

/// The notes laid out, held only while they are open.
pub struct Notes {
    text: NoteText,
    scroll: Scroll,
    size: ReaderSize,
}

fn releases<'a>(sections: &'a [Section<'a>]) -> Vec<Release<'a>> {
    sections.iter().map(|section| Release { version: section.version, notes: &section.notes }).collect()
}

impl Notes {
    /// Every version the app carries, at `size`.
    pub fn carried(size: ReaderSize) -> Notes {
        let text = changes::unpack();
        let text = NoteText::new(paragraphs(&releases(&changes::sections(&text))), size);
        Notes { text, scroll: Scroll::default(), size }
    }

    /// What is new since `from`.
    pub fn after_update(from: &str, size: ReaderSize) -> Notes {
        let news = changes::unpack();
        let title = language::fill(Label::UpdateDoneTitle, &[server::VERSION]);
        let change = capitalized(&language::fill(Label::JobVersionChange, &[from, server::VERSION]));
        let head = [Paragraph::Title(title), Paragraph::Change(change), Paragraph::Gap];
        let all = head.into_iter().chain(paragraphs(&releases(&changes::news(&news, from)))).collect();
        let text = NoteText::new(all, size);
        Notes { text, scroll: Scroll::default(), size }
    }

    /// Face buttons close, L and R resize; the rest scrolls.
    pub fn input(&mut self, keys: &Keys) -> Outcome {
        reader::input(&mut self.text, (&mut self.scroll, &mut self.size), keys, CLOSES)
    }

    /// Text alone on both screens: no keys, no controls.
    pub fn screens(&mut self, status: Status, tab: Tab) -> (TopScreen, BottomScreen) {
        let text = &self.text;
        let (above, below) = reader::views(text.total(), self.scroll.offset(), self.size, |i| text.row(i));
        let top = TopScreen {
            status,
            body: Top::Reader(above),
            hints: Vec::new(),
            has_tabs: false,
            screenshot: None,
            held: None,
        };
        (top, BottomScreen { tab, body: Bottom::Reader(below), prompt: None, flow: None, held: None })
    }
}
