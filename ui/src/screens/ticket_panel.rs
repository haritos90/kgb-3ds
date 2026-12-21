//! The selected ticket: its facts and controls.

use super::button::Button;
use super::card::panel;
use super::controls::{self, ROW_TOP};
use super::header::{Fit, Header};
use super::measure::{BODY_TOP, CARD_WIDTH, MARGIN, NARROW_GAP, TIGHT_GAP};
use super::page::{Page, Shape};
use super::parts::{Rect, rect};
use super::ticket_list::letter;
use super::title_panel::part_tone;
use super::writing::{middle_baseline, put};
use crate::canvas::Canvas;
use crate::lang::{Language, Locale};
use crate::model::controls::arrows;
use crate::model::{TicketFact, TicketPanel, TicketPart};
use crate::text::Text;

const CARD: Rect = rect(MARGIN, BODY_TOP, CARD_WIDTH, 128);
const PAD_X: i32 = MARGIN;
const LEFT: i32 = CARD.x + PAD_X;
/// Room of "Console 00000000 Unrestricted".
const LEFT_WIDTH: i32 = 176;
const COLUMN_GAP: i32 = TIGHT_GAP;
const RIGHT: i32 = LEFT + LEFT_WIDTH + COLUMN_GAP;
const RIGHT_WIDTH: i32 = CARD.x + CARD.w - PAD_X - RIGHT;
const FACT_TOP: i32 = 37;
const FACT_HEIGHT: i32 = 20;
/// Rows of facts the card holds.
const FACT_ROWS: usize = 5;
/// Label to value, and value to verdict.
const LABEL_GAP: i32 = TIGHT_GAP;
const VERDICT_GAP: i32 = NARROW_GAP;

fn pads(language: Language) -> Vec<Button<'static>> {
    // The header's back button stands for B.
    controls::plain(&[arrows::UP, arrows::DOWN], ROW_TOP, language)
}

/// What the verdict takes after the value, gap included.
fn verdict_width(ticket_fact: &TicketFact) -> i32 {
    if ticket_fact.verdict.is_empty() { 0 } else { VERDICT_GAP + Text::Compact.width(&ticket_fact.verdict) }
}

/// Whether every fact fits its column whole.
pub fn ticket_facts_fit(ticket_panel: &TicketPanel) -> bool {
    let width = |ticket_fact: &TicketFact| {
        Text::Caption.width(&ticket_fact.label)
            + LABEL_GAP
            + Text::Compact.width(&ticket_fact.value)
            + verdict_width(ticket_fact)
    };
    ticket_panel.left.iter().all(|ticket_fact| width(ticket_fact) <= LEFT_WIDTH)
        && ticket_panel.right.iter().all(|ticket_fact| width(ticket_fact) <= RIGHT_WIDTH)
}

/// A small label, a bold value, then a toned verdict.
fn fact(canvas: &mut Canvas, (x, y, width): (i32, i32, i32), ticket_fact: &TicketFact) {
    let colors = canvas.palette;
    let (base, right) = (middle_baseline(Text::Compact, y, FACT_HEIGHT), x + width);
    let start = put(canvas, Text::Caption, x, base, width, &ticket_fact.label) + LABEL_GAP;
    let end = put(canvas, Text::Compact, start, base, right - start - verdict_width(ticket_fact), &ticket_fact.value)
        + VERDICT_GAP;
    put(canvas, Text::Compact.inked(colors.tone(ticket_fact.tone)), end, base, right - end, &ticket_fact.verdict);
}

impl Page for TicketPanel {
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        Shape::new(header(self, language), pads(language))
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        panel(canvas, CARD);
        for (facts, (x, width)) in [(&self.left, (LEFT, LEFT_WIDTH)), (&self.right, (RIGHT, RIGHT_WIDTH))] {
            for (i, ticket_fact) in facts.iter().take(FACT_ROWS).enumerate() {
                fact(canvas, (x, FACT_TOP + i as i32 * FACT_HEIGHT, width), ticket_fact);
            }
        }
    }
}

/// The name, with the part's letter in its colour.
fn header(ticket_panel: &TicketPanel, language: Language) -> Header<'_> {
    let header = Header::new(&ticket_panel.name, &ticket_panel.position).back(true);
    match ticket_panel.part {
        Some(TicketPart { slot, part }) => header.fit(Fit::Tag(language.text(letter(slot)), part_tone(part))),
        None => header,
    }
}
