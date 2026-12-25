//! The editor's keys on the touch screen, finger sized.

mod field;
mod marks;

use super::BOTTOM;
use super::button::{self, Button, CONTROL_HEIGHT, Look, Tint, fader};
use super::ink::{self, Shape as Mark};
use super::keycap::{self, Cap};
use super::measure::{BUTTON_RADIUS, TIGHT_GAP};
use super::page::{Frame, Page, Shape};
use super::parts::{Rect, raised, rect, shadowed};
use super::writing::{clip, put_mid};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::{Label, Language, Locale};
use crate::model::{
    Back, CaretMove, Key, KeyAction, KeyDef, KeyPage, KeyRow, Keyboard, ROW_KEYS, Shift, Spot, Touch, VimBoard,
};
use crate::palette::Palette;
use crate::text::Text;

/// One key's room across and down, gaps included.
pub const KEY_PITCH: i32 = 40;
/// A face leaves this much of its cell each side.
const KEY_INSET: i32 = 2;
const KEYS_TOP: i32 = 40;
/// Back, the file's words and Save, above the keys.
const TOP_ROW: Rect = rect(KEY_INSET, KEY_INSET, BOTTOM.0 - 2 * KEY_INSET, KEY_PITCH - 3 * KEY_INSET);
const BACK: Rect = rect(TOP_ROW.x, TOP_ROW.y, 48, TOP_ROW.h);
const SAVE_LEAST: i32 = 64;
const WORD_PADDING: i32 = 10;
const WORD_LEAST: i32 = KEY_PITCH - 2 * KEY_INSET;
/// The strip's keys are narrower, so six fit.
const STRIP_KEY: i32 = 28;
const STRIP_KEY_PADDING: i32 = 6;
const MARK_SIZE: i32 = 16;
/// The open page's notch, rows tall and half wide.
const NOTCH: i32 = 4;

impl Page for Keyboard {
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        let save = save(language, self).enabled(self.can_save);
        Shape::new(None, vec![back(language, self), save])
    }

    fn body(&self, canvas: &mut Canvas, shape: &Shape) {
        let end = shape.controls.last().map_or(TOP_ROW.right(), |save| save.area.x);
        field::draw(canvas, self, end);
        let faces = strip_faces(self, end);
        for (i, face) in faces.keys.iter().enumerate() {
            draw_strip_key(canvas, self, i, *face);
        }
        for (i, word) in faces.words.iter().enumerate() {
            draw_word(canvas, self, i, *word);
        }
        for (at, row) in self.rows().into_iter().enumerate() {
            for (i, def) in row.keys.iter().enumerate() {
                draw_key(canvas, self, (Spot::Key { row: at, index: i }, *def), face(cell(row, at, i)));
            }
        }
    }

    fn frame(&self) -> Frame {
        Frame::Whole
    }

    fn touch(&self, language: Language, x: i32, y: i32) -> Option<Touch> {
        let save = save(language, self).area;
        let faces = strip_faces(self, save.x);
        let reach = |faces: &[Rect]| faces.iter().position(|face| face.outset(KEY_INSET).has(x, y));
        let spot = reach(&faces.keys).map(Spot::Strip).or_else(|| reach(&faces.words).map(Spot::Word));
        let clear = || field::cross_face(self, save.x).filter(|face| face.outset(KEY_INSET).has(x, y));
        let spot = spot.or_else(|| clear().map(|_| Spot::Clear)).or_else(|| key_at(self.rows(), x, y));
        if let Some(at) = spot.and_then(|spot| self.spots().iter().position(|each| *each == spot)) {
            return Some(Touch::Row(at));
        }
        // The gaps round Back and Save still reach them.
        let reach = |area: Rect| area.outset(KEY_INSET).has(x, y);
        let save = (self.can_save && reach(save)).then_some(Touch::Key(Key::Y));
        save.or_else(|| reach(BACK).then_some(Touch::Key(Key::B)))
    }
}

/// How many of `words` fit the strip with `vim` keys.
pub fn words_shown(language: Language, vim: Option<VimBoard>, words: &[String]) -> usize {
    let board = Keyboard { vim, words: words.to_vec(), ..Keyboard::default() };
    strip_faces(&board, save(language, &board).area.x).words.len()
}

/// B's key: back with standard keys, else what B does.
fn back(language: Language, board: &Keyboard) -> Button<'static> {
    let label = match (&board.line, board.vim, board.back) {
        (Some(_), ..) => Label::ControlCancel,
        (None, None, _) => return Button::back(BACK),
        (None, Some(_), Back::Close) => Label::ControlExit,
        (None, Some(_), Back::Escape) => Label::KeyEscape,
    };
    let label = language.text(label);
    let area = rect(BACK.x, BACK.y + (BACK.h - CONTROL_HEIGHT) / 2, BACK.w, CONTROL_HEIGHT);
    Button::new(Key::B, label, Look::Control(Tint::Plain), area)
}

/// Save, or a line's Done, as wide as its label.
fn save(language: Language, board: &Keyboard) -> Button<'static> {
    let label = language.text(if board.line.is_some() { Label::ButtonDone } else { Label::ButtonSave });
    let w = button::natural(Key::Y, label).max(SAVE_LEAST);
    Button::new(Key::Y, label, Look::Wide(Tint::Primary), rect(TOP_ROW.right() - w, TOP_ROW.y, w, TOP_ROW.h))
}

/// The strip's faces: its keys, then words, all whole.
struct StripFaces {
    keys: Vec<Rect>,
    words: Vec<Rect>,
}

/// The faces of what fits on the strip before `end`.
fn strip_faces(board: &Keyboard, end: i32) -> StripFaces {
    let mut x = BACK.right() + 2 * KEY_INSET;
    let mut place = |w: i32| {
        let fits = x + w <= end - 2 * KEY_INSET;
        let face = rect(x, TOP_ROW.y, w, TOP_ROW.h);
        x += w + 2 * KEY_INSET;
        fits.then_some(face)
    };
    let keys = board.strip_keys().iter().map(|key| strip_key_label(board, *key));
    let keys = keys.map(|label| (Text::Value.width(&label) + 2 * STRIP_KEY_PADDING).max(STRIP_KEY));
    let keys: Vec<Rect> = keys.map_while(&mut place).collect();
    let words = board.strip_words().iter().map(|word| (Text::Value.width(word) + 2 * WORD_PADDING).max(WORD_LEAST));
    StripFaces { words: words.map_while(&mut place).collect(), keys }
}

/// What a strip key shows: its character as typed.
fn strip_key_label(board: &Keyboard, key: KeyAction) -> String {
    // Commands and offers are all characters.
    if let KeyAction::Char(character) = key { board.typed(character).to_string() } else { String::new() }
}

/// Where key `index` of row `line` answers taps.
fn cell(row: KeyRow, line: usize, index: usize) -> Rect {
    let x = |part: u8| BOTTOM.0 * i32::from(part) / i32::from(row.parts);
    let start = row.start(index);
    let span = row.keys.get(index).map_or(0, |key| key.span);
    let top = KEYS_TOP - KEY_INSET + line as i32 * KEY_PITCH;
    let bottom = if line + 1 == ROW_KEYS { BOTTOM.1 } else { top + KEY_PITCH };
    rect(x(start), top, x(start + span) - x(start), bottom - top)
}

/// The key a tap reaches; gaps reach the nearest.
fn key_at(rows: [KeyRow; ROW_KEYS], x: i32, y: i32) -> Option<Spot> {
    let top = KEYS_TOP - KEY_INSET;
    let line = usize::try_from((y - top).div_euclid(KEY_PITCH)).ok()?.min(ROW_KEYS - 1);
    let row = rows[line];
    let distance = |i: &usize| {
        let cell = cell(row, line, *i);
        (cell.x - x).max(x + 1 - cell.right()).max(0)
    };
    (0..row.keys.len()).min_by_key(distance).map(|index| Spot::Key { row: line, index })
}

/// The key drawn inside its cell.
fn face(cell: Rect) -> Rect {
    rect(cell.x + KEY_INSET, cell.y + KEY_INSET, cell.w - 2 * KEY_INSET, KEY_PITCH - 2 * KEY_INSET)
}

/// The console key whose press a face answers too.
fn key_of(board: &Keyboard, action: Option<KeyAction>) -> Option<Key> {
    match action {
        // X types `x` where keys give commands.
        Some(KeyAction::Backspace) if !board.is_command_mode() => Some(Key::X),
        Some(KeyAction::Char('x')) if is_x_command(board) => Some(Key::X),
        Some(KeyAction::Enter) => Some(Key::A),
        Some(KeyAction::Shift) => Some(Key::Select),
        // The open letters key steps keyboards where START does.
        Some(KeyAction::Page(KeyPage::Letters)) if board.page == KeyPage::Letters && board.can_switch() => {
            Some(Key::Start)
        }
        // The D-pad makes vim's moves, so their keys light.
        Some(KeyAction::Char(letter)) if board.is_command_mode() && board.typed(letter) == letter => d_pad_of(letter),
        Some(KeyAction::Page(page)) if page == board.page.step(-1) => Some(Key::L),
        Some(KeyAction::Page(page)) if page == board.page.step(1) => Some(Key::R),
        _ => None,
    }
}

/// The D-pad direction vim's `letter` moves.
fn d_pad_of(letter: char) -> Option<Key> {
    match letter {
        'h' => Some(Key::Left),
        'j' => Some(Key::Down),
        'k' => Some(Key::Up),
        'l' => Some(Key::Right),
        _ => None,
    }
}

/// A face's fill and ink, lit while pressed or held.
fn skin(canvas: &mut Canvas, board: &Keyboard, (spot, action): (Spot, Option<KeyAction>), face: Rect) -> (u32, u32) {
    let colors = canvas.palette;
    let key = key_of(board, action);
    if board.pressed == Some(spot) || canvas.lights(key.as_slice(), face.x, face.y, face.w, face.h) {
        return Tint::Held.fill_ink(colors);
    }
    match action {
        None | Some(KeyAction::Char(_)) => (colors.inset, colors.text),
        Some(KeyAction::Space) => (colors.inset, colors.muted_text),
        Some(KeyAction::Page(page)) if page == board.page => (colors.open_tab, colors.open_tab_text),
        Some(KeyAction::Page(_)) => (colors.bar, colors.muted_text),
        // Some themes give buttons the chosen colour.
        Some(KeyAction::Shift) if board.shift == Shift::Locked => Tint::Primary.fill_ink(colors),
        Some(KeyAction::Undo) if !board.can_undo => faded(colors),
        Some(KeyAction::Redo) if !board.can_redo => faded(colors),
        Some(_) => Tint::Plain.fill_ink(colors),
    }
}

/// Nothing to do: greyed like a disabled button.
fn faded(colors: &Palette) -> (u32, u32) {
    let (fill, ink) = Tint::Plain.fill_ink(colors);
    let fade = fader(colors, false);
    (fade(fill), fade(ink))
}

fn draw_strip_key(canvas: &mut Canvas, board: &Keyboard, i: usize, face: Rect) {
    let spot = Spot::Strip(i);
    let Some(key) = board.strip_keys().get(i).copied() else { return };
    let (fill, ink) = skin(canvas, board, (spot, Some(key)), face);
    raised(canvas, face, BUTTON_RADIUS, fill);
    let label = strip_key_label(board, key);
    shadowed(canvas, (fill, ink), |canvas, ink, drop| {
        put_mid(canvas, Text::Value.inked(ink), face.face().lowered(drop), &label);
    });
}

fn draw_word(canvas: &mut Canvas, board: &Keyboard, i: usize, face: Rect) {
    let spot = Spot::Word(i);
    let (fill, ink) = skin(canvas, board, (spot, None), face);
    raised(canvas, face, BUTTON_RADIUS, fill);
    let word = board.words.get(i).map_or("", String::as_str);
    let word = clip(Text::Value, word, face.w - WORD_PADDING, Cut::End);
    shadowed(canvas, (fill, ink), |canvas, ink, drop| {
        put_mid(canvas, Text::Value.inked(ink), face.face().lowered(drop), &word);
    });
}

fn draw_key(canvas: &mut Canvas, board: &Keyboard, (spot, def): (Spot, KeyDef), face: Rect) {
    let (fill, ink) = skin(canvas, board, (spot, Some(def.action)), face);
    raised(canvas, face, BUTTON_RADIUS, fill);
    let area = face.face();
    if def.action == KeyAction::Backspace && !board.is_command_mode() {
        return backspace(canvas, area, (fill, ink));
    }
    if def.action == KeyAction::Char('x') && is_x_command(board) {
        return x_letter(canvas, area, (fill, ink));
    }
    if def.action == KeyAction::Page(board.page) {
        notch(canvas, area, ink);
    }
    let shown = shown(canvas, board, def);
    shadowed(canvas, (fill, ink), |canvas, ink, drop| match &shown {
        Shown::Glyph(glyph) => put_mid(canvas, Text::Title.inked(ink), area.lowered(drop), glyph),
        Shown::Word(word) => put_mid(canvas, Text::Value.inked(ink), area.lowered(drop), word),
        Shown::Mark(mark) => {
            let (x, y) = (area.x + (area.w - MARK_SIZE) / 2, area.y + (area.h - MARK_SIZE) / 2 + drop);
            ink::icon(canvas, mark, x, y, MARK_SIZE, ink);
        }
    });
}

/// The open page's mark: a triangle, as tabs show.
fn notch(canvas: &mut Canvas, area: Rect, ink: u32) {
    let middle = area.x + area.w / 2;
    for i in 0..NOTCH {
        canvas.rect(middle - NOTCH + i, area.y + i, 2 * (NOTCH - i) + 1, 1, ink);
    }
}

/// X's badge, then the mark: X deletes too.
fn backspace(canvas: &mut Canvas, area: Rect, (fill, ink): (u32, u32)) {
    let x = x_badge(canvas, area, (fill, ink), MARK_SIZE);
    let y = area.y + (area.h - MARK_SIZE) / 2;
    shadowed(canvas, (fill, ink), |canvas, ink, drop| ink::icon(canvas, marks::BACKSPACE, x, y + drop, MARK_SIZE, ink));
}

/// The `x` key while X gives that command too.
fn is_x_command(board: &Keyboard) -> bool {
    board.is_command_mode() && board.typed('x') == 'x'
}

/// X's badge, then the letter `x`.
fn x_letter(canvas: &mut Canvas, area: Rect, (fill, ink): (u32, u32)) {
    let w = Text::Title.width("x");
    let x = x_badge(canvas, area, (fill, ink), w);
    shadowed(canvas, (fill, ink), |canvas, ink, drop| {
        put_mid(canvas, Text::Title.inked(ink), rect(x, area.y + drop, w, area.h), "x");
    });
}

/// X's badge centred with `after`; returns where that starts.
fn x_badge(canvas: &mut Canvas, area: Rect, (fill, ink): (u32, u32), after: i32) -> i32 {
    let colors = canvas.palette;
    let w = keycap::width(Key::X) + TIGHT_GAP + after;
    let x = area.x + (area.w - w) / 2;
    let cap = Cap::on_face(colors, fill, ink).for_key(colors, Key::X);
    keycap::raised(canvas, x, area.y + (area.h - keycap::HEIGHT) / 2, Key::X, cap) + TIGHT_GAP
}

/// What a key face shows.
enum Shown {
    /// A character typed or an arrow, large.
    Glyph(String),
    Word(&'static str),
    Mark(&'static [Mark]),
}

/// A narrow key shows a mark, a wide one words.
const WORDED: u8 = 4;

fn shown(canvas: &Canvas, board: &Keyboard, def: KeyDef) -> Shown {
    let word = |label: Label| Shown::Word(canvas.label(label));
    match def.action {
        KeyAction::Char(character) => Shown::Glyph(board.typed(character).to_string()),
        KeyAction::Space => word(Label::KeySpace),
        KeyAction::Enter if def.span >= WORDED => word(Label::KeyNewLine),
        KeyAction::Enter => Shown::Mark(marks::ENTER),
        KeyAction::Tab if def.span >= WORDED => word(Label::KeyTab),
        KeyAction::Tab => Shown::Mark(marks::TAB),
        KeyAction::Shift => Shown::Mark(match board.shift {
            Shift::Off => marks::SHIFT,
            Shift::Once => marks::SHIFT_ONCE,
            Shift::Locked => marks::SHIFT_LOCKED,
        }),
        KeyAction::Page(KeyPage::Letters) => Shown::Word(board.letters().label),
        KeyAction::Page(KeyPage::Digits) => word(Label::KeyDigits),
        KeyAction::Page(KeyPage::Marks) => word(Label::KeyMarks),
        KeyAction::Page(KeyPage::Move) => Shown::Mark(marks::MOVES),
        KeyAction::Move(motion) => moved(canvas, motion),
        KeyAction::DeleteToEnd => word(Label::KeyDeleteToEnd),
        KeyAction::Backspace => Shown::Mark(marks::BACKSPACE),
        KeyAction::Undo => Shown::Mark(marks::UNDO),
        KeyAction::Redo => Shown::Mark(marks::REDO),
        KeyAction::Clear => Shown::Mark(ink::CROSS),
        KeyAction::System => Shown::Mark(marks::SYSTEM),
    }
}

/// A move key: an arrow for one step, else words.
fn moved(canvas: &Canvas, motion: CaretMove) -> Shown {
    let label = match motion {
        CaretMove::Left => return Shown::Glyph("←".to_string()),
        CaretMove::Right => return Shown::Glyph("→".to_string()),
        CaretMove::Up => return Shown::Glyph("↑".to_string()),
        CaretMove::Down => return Shown::Glyph("↓".to_string()),
        CaretMove::WordLeft => Label::KeyWordLeft,
        CaretMove::WordRight => Label::KeyWordRight,
        CaretMove::LineStart => Label::KeyLineStart,
        CaretMove::LineEnd => Label::KeyLineEnd,
        CaretMove::PageUp => Label::KeyPageUp,
        CaretMove::PageDown => Label::KeyPageDown,
        CaretMove::FileStart => Label::KeyFileStart,
        CaretMove::FileEnd => Label::KeyFileEnd,
    };
    Shown::Word(canvas.label(label))
}

#[cfg(test)]
mod tests;
