//! Everything known about one item, on a card.

use super::card::{fact_at, panel};
use super::files::kind_frame;
use super::header::Header;
use super::measure::{BODY_TOP, CARD_PADDING, CARD_WIDTH, MARGIN};
use super::page::{Page, Shape};
use super::parts::{Rect, rect};
use super::writing::{clip, middle_baseline};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::{Label, Locale};
use crate::model::Properties;
use crate::text::Text;

const CARD: Rect = rect(MARGIN, BODY_TOP, CARD_WIDTH, 164);
const PAD_X: i32 = CARD_PADDING;
/// The icon's frame: top, side, corners, and its icon.
const FRAME_TOP: i32 = 10;
const FRAME: i32 = 34;
const FRAME_RADIUS: i32 = 7;
const FRAME_ICON: i32 = 18;
/// From the frame to the name.
const NAME_GAP: i32 = 10;
const FACTS_SHOWN: usize = 6;
/// Name lines, and a line's pitch.
const NAME_LINES: usize = 2;
const NAME_PITCH: i32 = 17;
const FACTS_TOP: i32 = 85;
const FACT_PITCH: i32 = 37;
const FACT_GAP: i32 = 14;

/// The name over two lines at most.
pub(super) fn name_lines(name: &str, max: i32) -> Vec<String> {
    let words = Text::Value.face().wrap(name, max);
    if words.len() <= NAME_LINES && words.iter().all(|w| Text::Value.width(w) <= max) {
        return words;
    }
    let ends = name.char_indices().map(|(i, character)| i + character.len_utf8());
    let cut = ends.take_while(|end| Text::Value.width(&name[..*end]) <= max).last().unwrap_or(0);
    let cut = name[..cut].rfind(' ').filter(|at| *at > 0).unwrap_or(cut);
    vec![name[..cut].trim_end().to_string(), clip(Text::Value, name[cut..].trim_start(), max, Cut::Middle).into_owned()]
}

impl Page for Properties {
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        Shape::new(Header::new(language.text(Label::HeadProperties), &self.position).back(true), Vec::new())
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        card(canvas, self);
    }
}

/// The kind's frame, the name, the facts in two columns.
fn card(canvas: &mut Canvas, properties: &Properties) {
    let colors = canvas.palette;
    panel(canvas, CARD);
    let (x, y) = (CARD.x + PAD_X, CARD.y + FRAME_TOP);
    kind_frame(canvas, rect(x, y, FRAME, FRAME), FRAME_RADIUS, (FRAME_ICON, properties.kind));
    let left = x + FRAME + NAME_GAP;
    let lines = name_lines(&properties.name, CARD.right() - PAD_X - left);
    let top = y + (FRAME - NAME_PITCH * lines.len() as i32) / 2;
    for (i, line) in lines.iter().enumerate() {
        canvas.text(Text::Value, left, middle_baseline(Text::Value, top + i as i32 * NAME_PITCH, NAME_PITCH), line);
    }
    let w = (CARD.w - 2 * PAD_X - FACT_GAP) / 2;
    for (i, fact) in properties.facts.iter().take(FACTS_SHOWN).enumerate() {
        let (column, row) = (i as i32 % 2, i as i32 / 2);
        let at = (x + column * (w + FACT_GAP), FACTS_TOP + row * FACT_PITCH, w);
        fact_at(canvas, at, (&fact.label, &fact.value), colors.tone(fact.tone));
    }
}
