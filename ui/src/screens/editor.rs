//! The file being edited: its path, its rows, the caret.

use super::TOP;
use super::bar;
use super::ink;
use super::measure::{
    GROUP_GAP, HINT_BAR, LIST_RIGHT, LIST_TRACK, MARGIN, ROW_ICON, STRIP, STRIP_TEXT, STRIP_TITLE_LEFT, TEXT_GAP,
    TIGHT_GAP,
};
use super::pager::wrap_spans;
use super::pill;
use super::writing::{clip, middle_baseline, path_tail, put_right};
use crate::canvas::Canvas;
use crate::edit::{Layout, clusters};
use crate::font::{Cut, Span};
use crate::lang::Label;
use crate::model::{Caret, EditorPage, EditorRow, VimMode, VimNote, Window};
use crate::text::Text;

pub const EDITOR_ROWS: usize = 10;
/// The rows as the Circle Pad scrolls them.
pub const EDITOR_WINDOW: Window = Window { rows: EDITOR_ROWS, pitch: ROW_PITCH };
/// The fonts have no tab: it takes these spaces' room.
const TAB_SPACES: i32 = 4;
const SIXTEENTHS: i32 = 16;

const ROWS_TOP: i32 = 53;
const ROW_PITCH: i32 = 16;
/// Line numbers end here; the text starts past a gap.
const NUMBER_RIGHT: i32 = 32;
const TEXT_LEFT: i32 = 40;
/// The caret on the band: a bar with end ticks.
const CARET_WIDTH: i32 = 2;
const CARET_TICK: i32 = 6;
const DOT_RADIUS: i32 = 3;
/// A block caret, or a band past a line's end.
const LINE_END_WIDTH: i32 = 7;
/// Room for the waiting keys on vim's line.
const LINE_PENDING_MOST: i32 = 96;

/// The editor's rows: body face, ten rows, tabs as spaces.
pub struct EditorLayout;

/// The layout of every document on the editing page.
pub static EDITOR_LAYOUT: EditorLayout = EditorLayout;

/// A tab's room, in whole pixels.
fn tab_width() -> i32 {
    (TAB_SPACES * i32::from(Text::Body.face().glyph(' ').advance) + SIXTEENTHS / 2) / SIXTEENTHS
}

impl Layout for EditorLayout {
    fn shown(&self) -> usize {
        EDITOR_ROWS
    }

    fn wrap(&self, line: &str, row: &mut dyn FnMut(usize, usize)) {
        // The text before it may end half a pixel later.
        let tab = Span::even(tab_width() * SIXTEENTHS + SIXTEENTHS / 2);
        let spans = line.char_indices().zip(Text::Body.face().spans(line));
        let spans = spans.map(|(at, span)| (at, if at.1 == '\t' { tab } else { span }));
        wrap_spans(spans, line.len(), LIST_RIGHT - TEXT_LEFT, row);
    }

    fn width(&self, text: &str) -> i32 {
        tabbed(text, |_, _| {})
    }
}

/// Each piece between tabs with its place; returns the width.
fn tabbed(text: &str, mut piece: impl FnMut(i32, &str)) -> i32 {
    let (tab, mut x) = (tab_width(), 0);
    for (i, part) in text.split('\t').enumerate() {
        x += if i > 0 { tab } else { 0 };
        piece(x, part);
        x += Text::Body.width(part);
    }
    x
}

/// How vim draws: the caret's form, Visual's band.
#[derive(Clone, Copy, Default)]
struct Look {
    form: Form,
    is_visual: bool,
}

/// A bar between letters, or a block, or an underline.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Form {
    #[default]
    Bar,
    Block,
    /// Replace: the letter under it is written over.
    Under,
}

pub(super) fn draw(canvas: &mut Canvas, page: &EditorPage) {
    strip(canvas, page);
    let mode = page.vim.as_ref().map(|vim| vim.mode);
    let is_visual = matches!(mode, Some(VimMode::Visual | VimMode::VisualLine));
    let form = match mode {
        None | Some(VimMode::Insert) => Form::Bar,
        Some(VimMode::Replace) => Form::Under,
        Some(VimMode::Normal | VimMode::Visual | VimMode::VisualLine) => Form::Block,
    };
    let look = Look { form, is_visual };
    for (i, row) in page.rows.rows.iter().take(EDITOR_ROWS).enumerate() {
        let top = ROWS_TOP + i as i32 * ROW_PITCH;
        draw_row(canvas, top, row, (page.caret.filter(|caret| caret.row == i), look));
    }
    bar::list_thumb(canvas, LIST_TRACK, EDITOR_ROWS, &page.rows);
}

/// A row's band, number, text and caret.
fn draw_row(canvas: &mut Canvas, top: i32, row: &EditorRow, (caret, look): (Option<Caret>, Look)) {
    let colors = canvas.palette;
    // Visual shows the selection's band in place of the line's.
    if row.is_current && !look.is_visual {
        canvas.rect(0, top, TOP.0, ROW_PITCH, colors.selected_band);
        canvas.selected(|canvas| text(canvas, top, row));
    } else {
        text(canvas, top, row);
    }
    if let Some(band) = row.band {
        let start = TEXT_LEFT + tabbed(&row.text[..band.start], |_, _| {});
        let end = TEXT_LEFT + tabbed(&row.text[..band.end], |_, _| {});
        let end = if band.takes_line_end { end + LINE_END_WIDTH } else { end };
        canvas.rect(start, top, end - start, ROW_PITCH, colors.selected_band);
        let base = middle_baseline(Text::Body, top, ROW_PITCH);
        canvas.selected(|canvas| {
            tabbed(&row.text[band.start..band.end], |x, part| {
                canvas.text(Text::Body, start + x, base, part);
            });
        });
    }
    let Some(caret) = caret else { return };
    let before = row.text.get(..caret.at).unwrap_or(&row.text);
    let x = TEXT_LEFT + tabbed(before, |_, _| {});
    let (y, h) = (top + 1, ROW_PITCH - 2);
    if look.form != Form::Bar {
        return letter_caret(canvas, top, row, (x, before.len(), look.form));
    }
    let x = x - CARET_WIDTH / 2;
    let (tick, ink) = (x + CARET_WIDTH / 2 - CARET_TICK / 2, colors.selected_accent);
    canvas.rect(x, y, CARET_WIDTH, h, ink);
    canvas.rect(tick, y, CARET_TICK, CARET_WIDTH, ink);
    canvas.rect(tick, y + h - CARET_WIDTH, CARET_TICK, CARET_WIDTH, ink);
}

/// The caret on its letter, or under it in Replace.
fn letter_caret(canvas: &mut Canvas, top: i32, row: &EditorRow, (x, at, form): (i32, usize, Form)) {
    let colors = canvas.palette;
    let next = if at < row.text.len() { clusters::next(&row.text, at) } else { at };
    let letter = &row.text[at..next];
    let w = if letter.is_empty() { LINE_END_WIDTH } else { tabbed(letter, |_, _| {}) };
    if form == Form::Under {
        return canvas.rect(x, top + ROW_PITCH - 1 - CARET_WIDTH, w, CARET_WIDTH, colors.selected_accent);
    }
    canvas.rect(x, top + 1, w, ROW_PITCH - 2, colors.selected_accent);
    if letter != "\t" {
        canvas.text(Text::Body.inked(colors.on_chosen), x, middle_baseline(Text::Body, top, ROW_PITCH), letter);
    }
}

/// The line's number on its first row, then text.
fn text(canvas: &mut Canvas, top: i32, row: &EditorRow) {
    let colors = canvas.palette;
    let base = middle_baseline(Text::Body, top, ROW_PITCH);
    if let Some(number) = row.number {
        let ink = if row.is_current { colors.accent } else { colors.muted_text };
        put_right(canvas, Text::Detail.inked(ink), NUMBER_RIGHT, base, NUMBER_RIGHT, &number.to_string());
    }
    // Rows are wrapped to fit, so nothing is cut.
    tabbed(&row.text, |x, part| {
        canvas.text(Text::Body, TEXT_LEFT + x, base, part);
    });
}

/// The path, whether it is saved, the caret's place.
fn strip(canvas: &mut Canvas, page: &EditorPage) {
    let colors = canvas.palette;
    canvas.rect(STRIP.x, STRIP.y, STRIP.w, STRIP.h, colors.bar);
    let area = STRIP_TEXT;
    ink::icon(canvas, ink::FILE, area.x, area.y + (area.h - ROW_ICON) / 2, ROW_ICON, colors.text);
    let base = middle_baseline(Text::Detail, area.y, area.h);
    let line = canvas.language.fill(Label::EditorLine, &[&page.line.to_string()]);
    let column = canvas.language.fill(Label::EditorColumn, &[&page.column.to_string()]);
    let place = format!("{line} · {column}");
    let mut right = put_right(canvas, Text::Detail, area.right(), base, area.w / 2, &place);
    if page.is_unsaved {
        let label = canvas.label(Label::EditorUnsaved);
        let start = put_right(canvas, Text::Detail.inked(colors.warning), right - TEXT_GAP, base, area.w / 4, label);
        let dot = start - TIGHT_GAP - DOT_RADIUS;
        canvas.circle(dot, area.y + area.h / 2, DOT_RADIUS, colors.warning);
        right = dot - DOT_RADIUS;
    }
    let left = area.x + STRIP_TITLE_LEFT;
    let shown = path_tail(Text::Value, &page.folders, &page.name, right - TEXT_GAP - left);
    let base = middle_baseline(Text::Value, area.y, area.h);
    let end = canvas.text(Text::Value.inked(colors.muted_text), left, base, &shown.folders);
    canvas.text(Text::Value, end, base, &shown.name);
}

fn mode_label(mode: VimMode) -> Label {
    match mode {
        VimMode::Normal => Label::VimNormal,
        VimMode::Insert => Label::VimInsert,
        VimMode::Visual => Label::VimVisual,
        VimMode::VisualLine => Label::VimVisualLine,
        VimMode::Replace => Label::VimReplace,
    }
}

/// The mode's name in its fill at `x`, `y`.
fn mode_tag(canvas: &mut Canvas, mode: VimMode, x: i32, y: i32) -> i32 {
    let colors = canvas.palette;
    let (ink, fill) = match mode {
        VimMode::Normal => (colors.on_primary, colors.primary),
        VimMode::Insert => (colors.on_target, colors.target),
        VimMode::Visual | VimMode::VisualLine => (colors.on_chosen, colors.chosen),
        // Writing over is drawn as deleting is.
        VimMode::Replace => (colors.on_danger, colors.danger),
    };
    let label = canvas.label(mode_label(mode));
    pill::tag(canvas, x, y, label, ink, fill)
}

/// Vim's last line: mode, line or note; waiting keys right.
pub(super) fn vim_line(canvas: &mut Canvas, page: &EditorPage) {
    let Some(vim) = &page.vim else { return };
    let (colors, bar) = (canvas.palette, HINT_BAR);
    canvas.rect(bar.x, bar.y, bar.w, bar.h, colors.bar);
    let mut right = TOP.0 - MARGIN;
    if !vim.pending.is_empty() {
        let base = middle_baseline(Text::Body, bar.y, bar.h);
        right = put_right(canvas, Text::Body, right, base, LINE_PENDING_MOST, &vim.pending) - GROUP_GAP;
    }
    match (&vim.line, vim.note) {
        (Some(line), _) => typed_line(canvas, line, right),
        (None, Some(note)) => {
            let style = Text::Caption.inked(colors.warning);
            let note = clip(style, canvas.label(note_label(note)), right - MARGIN, Cut::End);
            canvas.text(style, MARGIN, middle_baseline(style, bar.y, bar.h), &note);
        }
        (None, None) => {
            let y = bar.y + (bar.h - pill::TAG_HEIGHT) / 2;
            mode_tag(canvas, vim.mode, MARGIN, y);
        }
    }
}

/// The search or ex line, its start cut to fit.
fn typed_line(canvas: &mut Canvas, line: &str, right: i32) {
    let (colors, bar, style) = (canvas.palette, HINT_BAR, Text::Body.inked(canvas.palette.text));
    let shown = path_tail(style, "", line, right - MARGIN - CARET_WIDTH);
    let base = middle_baseline(style, bar.y, bar.h);
    let end = canvas.text(style, MARGIN, base, &format!("{}{}", shown.folders, shown.name));
    canvas.rect(end, bar.y + 2, CARET_WIDTH, bar.h - 4, colors.selected_accent);
}

fn note_label(note: VimNote) -> Label {
    match note {
        VimNote::NotFound => Label::VimNotFound,
        VimNote::UnknownCommand => Label::VimUnknownCommand,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_fit_the_page_and_a_tab_takes_four_spaces() {
        let line = "recent = /roms/advance/Green Gem.gba;/roms/advance/Pocket Golf.gba;/roms/advance/Sky Racer.gba";
        let mut rows = Vec::new();
        EDITOR_LAYOUT.wrap(line, &mut |start, end| rows.push(&line[start..end]));
        assert_eq!(
            rows,
            ["recent = /roms/advance/Green", "Gem.gba;/roms/advance/Pocket", "Golf.gba;/roms/advance/Sky Racer.gba"]
        );
        assert!(rows.iter().all(|row| EDITOR_LAYOUT.width(row) <= LIST_RIGHT - TEXT_LEFT), "{rows:?}");
        assert!((EDITOR_LAYOUT.width("\tkey") - EDITOR_LAYOUT.width("    key")).abs() <= 1);
        assert_eq!(EDITOR_LAYOUT.shown(), EDITOR_ROWS);
    }

    #[test]
    fn rows_with_tabs_between_words_fit_the_page() {
        let pieces = ["I\t", "*\t", "key\t", "\t", "name = 1\t"];
        for piece in pieces {
            let line = format!("{}end", piece.repeat(60));
            EDITOR_LAYOUT.wrap(&line, &mut |start, end| {
                let row = &line[start..end];
                assert!(EDITOR_LAYOUT.width(row) <= LIST_RIGHT - TEXT_LEFT, "{row:?}: {}", EDITOR_LAYOUT.width(row));
            });
        }
    }
}
