//! A start question: why on top, answers below.

use super::BOTTOM;
use super::bar;
use super::button::{Button, Look, STACK_GAP, STACKED_HEIGHT, Tint};
use super::card::panel;
use super::header::Header;
use super::measure::{BODY_TOP, CARD_PADDING, CARD_WIDTH, MARGIN, TEXT_GAP, TOP_CARD};
use super::page::{Frame, Layer, Page, Shape};
use super::parts::{part, rect};
use super::writing::{below, clip, middle_baseline, put};
use crate::canvas::{Canvas, note_dropped};
use crate::font::Cut;
use crate::lang::Locale;
use crate::model::{Key, SetupAnswer, SetupAnswers, SetupQuestion};
use crate::text::Text;

/// The question's card: greeting, step and bar, question, sentences.
const PADDING: i32 = 14;
const LEFT: i32 = TOP_CARD.x + PADDING;
const ROOM: i32 = TOP_CARD.w - 2 * PADDING;
/// Each block's face and row pitch.
const GREETING: (Text, i32) = (Text::Title, 20);
const QUESTION: (Text, i32) = (Text::Value, 16);
const LINE: (Text, i32) = (Text::Body, 16);
const STEP_HEIGHT: i32 = 14;
const BAR_HEIGHT: i32 = bar::NORMAL;
/// The blocks fill the card between these.
const BLOCKS_TOP: i32 = TOP_CARD.y + 6;
const BLOCKS_END: i32 = TOP_CARD.bottom() - 4;
/// The blocks follow one another; spare room stays below.
const GAP: i32 = 5;
/// The setting over its value, then any note.
const SETTING_LEFT: i32 = MARGIN + CARD_PADDING;
const SETTING_ROOM: i32 = CARD_WIDTH - 2 * CARD_PADDING;
const SETTING_TOP: i32 = 12;
const SETTING: (Text, i32) = (Text::Title, 20);
const VALUE: (Text, i32) = (Text::Body, 16);
const VALUE_GAP: i32 = 2;
const NOTE_GAP: i32 = 2;
const MOST_ROWS: usize = 2;
/// Answers stack up from here, the first on top.
const ANSWERS_END: i32 = BOTTOM.1 - MARGIN;
/// A hint under its button, then room before the next.
const HINT_GAP: i32 = 2;
const HINT_HIGH: i32 = 13;
const HINT_AFTER: i32 = 4;

/// `text` in rows of `room`, broken only at plain spaces.
pub(super) fn rows(style: Text, text: &str, room: i32) -> Vec<String> {
    let fits = |row: &str| style.face().holds(row, room);
    let mut rows: Vec<String> = Vec::new();
    for word in text.split(' ') {
        match rows.last_mut() {
            Some(row) if fits(&format!("{row} {word}")) => *row = format!("{row} {word}"),
            _ => rows.push(word.to_string()),
        }
    }
    // A last word alone takes the one before it.
    if let [.., before, last] = rows.as_mut_slice()
        && !last.contains(' ')
        && let Some((head, word)) = before.rsplit_once(' ')
        && fits(&format!("{word} {last}"))
    {
        (*before, *last) = (head.to_string(), format!("{word} {last}"));
    }
    rows
}

/// At most `most` rows of `room`, the last clipped.
fn rows_within(style: Text, text: &str, room: i32, most: usize) -> Vec<String> {
    let mut all = rows(style, text, room);
    if all.len() > most {
        let rest = all.split_off(most - 1).join(" ");
        all.push(rest);
    }
    all.iter().map(|row| style.face().fit(row, room, Cut::End)).collect()
}

/// `rows` in `face` from `top`, dropped past `end`; their end.
fn rows_down(
    canvas: &mut Canvas,
    (face, pitch): (Text, i32),
    (left, top, end): (i32, i32, i32),
    rows: &[String],
) -> i32 {
    for (i, row) in rows.iter().enumerate() {
        let top = top + i as i32 * pitch;
        let base = below(face, top);
        if top + pitch <= end {
            canvas.text(face, left, base, row);
        } else {
            note_dropped(face.face(), left, base, row);
        }
    }
    top + rows.len() as i32 * pitch
}

/// The step and its bar in a row from `top`.
fn step(canvas: &mut Canvas, setup_question: &SetupQuestion, top: i32) {
    let step_end =
        put(canvas, Text::Caption, LEFT, middle_baseline(Text::Caption, top, STEP_HEIGHT), ROOM, &setup_question.step);
    let bar_left = step_end + TEXT_GAP;
    let track = rect(bar_left, top + (STEP_HEIGHT - BAR_HEIGHT) / 2, LEFT + ROOM - bar_left, BAR_HEIGHT);
    bar::progress(
        canvas,
        track,
        part(setup_question.progress.done, setup_question.progress.total),
        canvas.palette.progress,
    );
}

/// Greeting, step and bar, question, sentences, from the top.
pub(super) fn top(canvas: &mut Canvas, setup_question: &SetupQuestion) {
    panel(canvas, TOP_CARD);
    let greeting = rows_within(GREETING.0, &setup_question.greeting, ROOM, 1);
    let title = rows(QUESTION.0, &setup_question.title, ROOM);
    let mut lines = Vec::new();
    for line in &setup_question.lines {
        lines.extend(rows(LINE.0, line, ROOM));
    }
    let step_top = rows_down(canvas, GREETING, (LEFT, BLOCKS_TOP, BLOCKS_END), &greeting) + GAP;
    step(canvas, setup_question, step_top);
    let title_end = rows_down(canvas, QUESTION, (LEFT, step_top + STEP_HEIGHT + GAP, BLOCKS_END), &title);
    rows_down(canvas, LINE, (LEFT, title_end + GAP, BLOCKS_END), &lines);
}

/// Each answer's button, full width, stacked up from the foot.
fn stacked<'a>(setup_answers: &'a SetupAnswers) -> Vec<Button<'a>> {
    let hint = |answer: &SetupAnswer| if answer.detail.is_empty() { 0 } else { HINT_GAP + HINT_HIGH + HINT_AFTER };
    let total: i32 =
        setup_answers.answers.iter().map(|answer| STACKED_HEIGHT + hint(answer) + STACK_GAP).sum::<i32>() - STACK_GAP;
    let mut y = ANSWERS_END - total;
    // Y's answer stands out.
    let place = |answer: &'a SetupAnswer| {
        let rect = rect(MARGIN, y, CARD_WIDTH, STACKED_HEIGHT);
        y += rect.h + hint(answer) + STACK_GAP;
        let tint = if answer.key == Key::Y { Tint::Primary } else { Tint::Quiet };
        Button::new(answer.key, answer.label.as_str(), Look::Wide(tint), rect)
    };
    setup_answers.answers.iter().map(place).collect()
}

/// Any hint under an answer's button.
fn answer(canvas: &mut Canvas, button: &Button, answer: &SetupAnswer) {
    let (colors, rect) = (canvas.palette, button.area);
    if !answer.detail.is_empty() {
        let hint = clip(Text::Detail, &answer.detail, SETTING_ROOM, Cut::End);
        let base = below(Text::Detail, rect.bottom() + HINT_GAP);
        canvas.text_center(Text::Detail.inked(colors.muted_text), rect.x + rect.w / 2, base, &hint);
    }
}

impl Page for SetupAnswers {
    /// The header; each answer a button, stacked from the foot.
    fn shape(&self, _: Locale) -> Shape<'_> {
        Shape::new(Header::new(&self.title, &self.step).back(self.has_back), stacked(self))
    }

    fn body(&self, canvas: &mut Canvas, shape: &Shape) {
        bottom(canvas, self, &shape.controls);
    }

    fn frame(&self) -> Frame {
        Frame::Whole
    }

    fn layer(&self) -> Option<Layer<'_>> {
        self.picker.as_ref().map(|picker| Layer::Values { picker, is_modal: true })
    }
}

/// The setting's name, its value and note, the answers' hints.
fn bottom(canvas: &mut Canvas, setup_answers: &SetupAnswers, places: &[Button]) {
    let foot = places.first().map_or(ANSWERS_END, |button| button.area.y) - TEXT_GAP;
    let card = rect(MARGIN, BODY_TOP, CARD_WIDTH, foot - BODY_TOP);
    panel(canvas, card);
    let (left, end) = (SETTING_LEFT, card.bottom());
    let name = rows_within(SETTING.0, &setup_answers.setting, SETTING_ROOM, MOST_ROWS);
    let name_end = rows_down(canvas, SETTING, (left, card.y + SETTING_TOP, end), &name);
    let value = rows_within(VALUE.0, &setup_answers.value, SETTING_ROOM, MOST_ROWS);
    let value_end = rows_down(canvas, VALUE, (left, name_end + VALUE_GAP, end), &value);
    if !setup_answers.note.is_empty() {
        rows_down(canvas, VALUE, (left, value_end + NOTE_GAP, end), &rows(VALUE.0, &setup_answers.note, SETTING_ROOM));
    }
    for (button, shown) in places.iter().zip(&setup_answers.answers) {
        answer(canvas, button, shown);
    }
}
