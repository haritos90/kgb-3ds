//! A text file on the top screen, read off-thread.

use server::platform::Fs;
use server::state::Note;
use server::text::{self, TEXT_CAP_BYTES, Text};
use ui::Label;
use ui::model::{Bottom, Command, FileKind, Key, List, Pager, ReaderSize, ReaderView, Scroll, TextPage, Top};
use ui::screens::{
    ReaderText, TEXT_ROWS, TEXT_WINDOW, TextRow, TextSource, reader_rows, reader_window, row_holding, text_rows,
};

use super::looks::Item;
use super::prompts::Blocked;
use super::reading::Reading;
use super::{Ask, Effect, Frame, Keys, Page, State, kinds};
use crate::app::App;
use crate::language;
use crate::nav::reader::{self, Outcome};

/// A text and its rows on the page.
pub struct Shown {
    text: Text,
    rows: Vec<TextRow>,
    /// The reader: one column down both screens.
    reader: Option<TextReader>,
}

/// The text wrapped at a size, and its scroll.
struct TextReader {
    rows: Vec<TextRow>,
    scroll: Scroll,
    size: ReaderSize,
}

impl Shown {
    /// The reader's two parts: its rows, then why it ends.
    fn views(&self) -> Option<(ReaderView, ReaderView)> {
        let reader = self.reader.as_ref()?;
        let tail = self.text.is_cut.then(|| language::fill(Label::ReaderCut, &[&language::size(TEXT_CAP_BYTES)]));
        let text = ReaderText { body: &self.text.body, rows: &reader.rows, tail };
        Some(reader::views(text.total(), reader.scroll.offset(), reader.size, |i| text.row(i)))
    }
}

/// Reads `item` and lays it out in rows.
fn read(fs: &dyn Fs, state: &server::state::State, item: &Item) -> Result<Shown, Blocked> {
    let text = text::read(fs, &item.path, TEXT_CAP_BYTES).map_err(|error| {
        state.log(Note::view_failed(item.name(), &error));
        Blocked::Unreadable
    })?;
    let rows = text_rows(&text.body);
    Ok(Shown { text, rows, reader: None })
}

fn rows(reading: &Reading<Shown>) -> &[TextRow] {
    reading.shown().map_or(&[], |shown| shown.rows.as_slice())
}

impl State {
    /// Shows `item` on the top screen once read.
    pub(super) fn read_text(&mut self, item: Item) {
        self.page = Page::Text;
        self.reading.open(item);
    }

    /// Takes a finished read, starts the wanted one; may ask.
    pub(super) fn text_prepare(&mut self, app: &App) -> Option<Ask> {
        let step = self.reading.advance(app, self.page == Page::Text, read);
        self.take_step(step)
    }

    /// Whether the text shows in the reader.
    pub fn is_in_reader(&self) -> bool {
        self.page == Page::Text && self.reading.shown().is_some_and(|shown| shown.reader.is_some())
    }

    /// B leaves, Y opens the reader; the pad scrolls.
    pub(super) fn text_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        if let Some(shown) = self.reading.shown_mut()
            && let Some(reader) = shown.reader.as_mut()
        {
            let mut text = TextSource { body: &shown.text.body, rows: &mut reader.rows, has_tail: shown.text.is_cut };
            return match reader::input(&mut text, (&mut reader.scroll, &mut reader.size), keys, reader::CLOSES) {
                Outcome::Closed => {
                    self.close_reader();
                    Effect::None
                }
                Outcome::Resized(size) => {
                    reader::keep(frame.app, size);
                    Effect::None
                }
                Outcome::Moved => Effect::None,
                Outcome::Still => Effect::Still,
            };
        }
        if keys.is_pressed(Key::Y) {
            self.open_reader(reader::size(&frame.settings));
            return Effect::None;
        }
        let step = self.reading.input(keys, TEXT_WINDOW, rows(&self.reading).len());
        self.take_step(step).map_or(Effect::None, Effect::Ask)
    }

    /// Wraps the text at `size`, at the row shown.
    fn open_reader(&mut self, size: ReaderSize) {
        let offset = self.reading.scrolled(TEXT_WINDOW, rows(&self.reading).len());
        let Some(shown) = self.reading.shown_mut() else { return };
        let at = shown.rows.get(TEXT_WINDOW.first(offset)).map_or(0, |row| row.start);
        let rows = reader_rows(&shown.text.body, size);
        let mut scroll = Scroll::default();
        scroll.set(row_holding(&rows, at) as i32 * reader_window(size).pitch);
        shown.reader = Some(TextReader { rows, scroll, size });
    }

    /// Back to the page of rows at the row read.
    fn close_reader(&mut self) {
        let Some(shown) = self.reading.shown_mut() else { return };
        let Some(reader) = shown.reader.take() else { return };
        let first = reader_window(reader.size).first(reader.scroll.offset());
        let at = reader.rows.get(first).map_or(0, |row| row.start);
        let row = row_holding(&shown.rows, at);
        self.reading.scroll_to(row as i32 * TEXT_WINDOW.pitch);
    }

    pub(super) fn text_top(&self) -> Top {
        if let Some((above, _)) = self.reading.shown().and_then(Shown::views) {
            return Top::Reader(above);
        }
        let reading = &self.reading;
        let rows = rows(reading);
        let body = reading.shown().map_or("", |shown| shown.text.body.as_str());
        let offset = reading.scrolled(TEXT_WINDOW, rows.len());
        let touched = TEXT_WINDOW.touched(offset, rows.len());
        let first = touched.start;
        let lines = rows[touched].iter().map(|row| body[row.start as usize..row.end as usize].to_string()).collect();
        let empty = if reading.is_read() { Label::EmptyText } else { Label::EmptyLoading };
        let rows = List { rows: lines, cursor: None, first, total: rows.len() };
        Top::Text(TextPage { rows, shift: TEXT_WINDOW.shift(offset), empty: language::string(empty) })
    }

    pub(super) fn text_bottom(&self) -> Bottom {
        if let Some((_, below)) = self.reading.shown().and_then(Shown::views) {
            return Bottom::Reader(below);
        }
        let reading = &self.reading;
        let item = reading.items().next();
        let total = rows(reading).len();
        let offset = reading.scrolled(TEXT_WINDOW, total);
        let first = TEXT_WINDOW.first(offset);
        let size = item.map_or_default(|item| language::size(item.size));
        let kind = item.map_or_default(|item| kinds::named_file(item.name()));
        let mut detail = language::fill(Label::FilesSummary, &[&kind, &size]);
        if reading.shown().is_some_and(|shown| shown.text.is_cut) {
            let part = language::fill(Label::TextFirst, &[&language::size(TEXT_CAP_BYTES)]);
            detail = language::fill(Label::FilesSummary, &[&detail, &part]);
        }
        Bottom::Pager(Pager {
            head: language::string(Label::HeadText),
            name: item.map_or_default(|item| item.name().to_string()),
            detail,
            icon: None,
            kind: FileKind::Text,
            window: TEXT_WINDOW,
            first,
            shown: total.saturating_sub(first).min(TEXT_ROWS),
            total,
            shift: TEXT_WINDOW.shift(offset),
            header: Some(Command::new(Key::Y, language::string(Label::ControlReader))),
            more: None,
        })
    }
}
