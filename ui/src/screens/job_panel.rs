//! The selected job: card, speed graph and controls.

use super::bar;
use super::button::{Button, Look, Tint};
use super::card::{fact_at, panel};
use super::controls::{self, ROW_TOP};
use super::header::{Fit, Header};
use super::job_parts::{bar_ink, chart, job_facts, kind_color, kind_label, kind_look, peak_rate};
use super::measure::{BODY_TOP, CARD_INSET, CARD_WIDTH, COLUMN_GAP, MARGIN, TEXT_GAP};
use super::page::{Layer, Page, Shape};
use super::parts::rect;
use super::parts::{Rect, part};
use super::pill::{self, TAG_HEIGHT};
use super::redraw::Part;
use super::size;
use super::writing::put_right;
use super::writing::{below, middle_baseline, put, put_cut};
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::{Label, Language, Locale};
use crate::model::controls::activity;
use crate::model::{Counts, JobDetail, JobPanel};
use crate::text::Text;

const CARD: Rect = rect(MARGIN, BODY_TOP, CARD_WIDTH, 74);
const GRAPH_CARD: Rect = rect(MARGIN, 109, CARD_WIDTH, 32);
/// The graph's title below its top, and the peak's room.
const GRAPH_TITLE_TOP: i32 = 3;
const PEAK_ROOM: i32 = 140;
const INSET: i32 = CARD_INSET;
const TAG_TOP: i32 = 38;
const BAR: Rect = rect(CARD.x + INSET, 58, CARD.w - 2 * INSET, bar::THICK);
const FACT_TOP: i32 = 69;
const FACT_GAP: i32 = 14;
const PEER_WIDTH: i32 = 180;
const CHART: Rect = rect(BAR.x, 126, BAR.w, 13);
const ACTION_LIMIT: usize = 2;
/// Rows of advice in the graph's card.
pub const ADVICE_ROWS: usize = 2;
const ADVICE_PITCH: i32 = 14;
const ADVICE_TOP: i32 = GRAPH_CARD.y + (GRAPH_CARD.h - ADVICE_ROWS as i32 * ADVICE_PITCH) / 2;

/// Up, Down, the actions, then the When done control.
fn pads(job_panel: &JobPanel, language: Language) -> Vec<Button<'_>> {
    let mut pads = controls::with_arrows(&job_panel.actions, ACTION_LIMIT, ROW_TOP, language);
    let count = pads.len() + 1;
    pads.iter_mut().enumerate().for_each(|(i, pad)| pad.area = controls::slot(i, count, ROW_TOP));
    let w = &job_panel.when_done;
    let tint = if w.is_set { Tint::Held } else { Tint::Plain };
    let (key, label) = (activity::WHEN_DONE.key, language.text(activity::WHEN_DONE.label));
    let when = Button::new(key, label, Look::Valued(tint, &w.value), controls::slot(count - 1, count, ROW_TOP));
    pads.push(when.enabled(w.is_enabled));
    pads
}

fn card(canvas: &mut Canvas, job_detail: &JobDetail) {
    let colors = canvas.palette;
    let look = kind_look(canvas, job_detail.kind);
    let text = canvas.label(kind_label(job_detail.kind));
    let x = pill::tag(canvas, CARD.x + INSET, TAG_TOP, text, look.ink, look.fill) + TEXT_GAP;
    let mut room = PEER_WIDTH;
    if let Some(percent) =
        (u128::from(job_detail.done.min(job_detail.total)) * 100).checked_div(u128::from(job_detail.total))
    {
        let text = canvas.language.fill(Label::PercentBig, &[&percent.to_string()]);
        let left = put_right(
            canvas,
            Text::Title,
            BAR.right(),
            middle_baseline(Text::Title, TAG_TOP, TAG_HEIGHT),
            BAR.w,
            &text,
        );
        room = room.min(left - FACT_GAP - x);
    }
    let base = middle_baseline(Text::Detail, TAG_TOP, TAG_HEIGHT);
    // Both ends stay: a cause may end in a status.
    let peer = Text::Detail.inked(colors.tone(job_detail.tone));
    let end = put_cut(canvas, peer, (x, base, room), &job_detail.peer, Cut::Middle);
    if !job_detail.note.is_empty() {
        let at = if job_detail.peer.is_empty() { x } else { end + TEXT_GAP };
        put(canvas, Text::Caption, at, base, room - (at - x), &job_detail.note);
    }
    bar::progress(
        canvas,
        BAR,
        part(job_detail.done, job_detail.total),
        bar_ink(colors, job_detail.tone, job_detail.kind),
    );
    let [first, rest @ ..] = job_facts(canvas.locale(), job_detail);
    let mut right = BAR.right();
    for (label, value) in rest.iter().rev() {
        let w = Text::Detail.width(label).max(Text::Value.width(value));
        fact_at(canvas, (right - w, FACT_TOP, w), (label, value), colors.text);
        right -= w + FACT_GAP;
    }
    let w = (right - BAR.x).max(0);
    // Without room for the total, the amount done alone.
    let alone = if job_detail.counts == Counts::Bytes {
        size(job_detail.done, canvas.locale())
    } else {
        canvas.marks.count(job_detail.done)
    };
    let done = if Text::Value.width(&first.1) > w { alone } else { first.1.clone() };
    fact_at(canvas, (BAR.x, FACT_TOP, w), (first.0, &done), colors.text);
}

fn graph(canvas: &mut Canvas, job_detail: &JobDetail) {
    let colors = canvas.palette;
    panel(canvas, GRAPH_CARD);
    if !job_detail.advice.is_empty() {
        for (at, line) in job_detail.advice.iter().take(ADVICE_ROWS).enumerate() {
            let base = middle_baseline(Text::Detail, ADVICE_TOP + at as i32 * ADVICE_PITCH, ADVICE_PITCH);
            put_cut(canvas, Text::Detail.inked(colors.tone(line.tone)), (BAR.x, base, BAR.w), &line.text, Cut::End);
        }
        return;
    }
    let base = below(Text::Detail, GRAPH_CARD.y + GRAPH_TITLE_TOP);
    // Scans count per second; other items have no speed.
    let count = || canvas.language.fill(Label::PeakCount, &[&canvas.marks.count(u64::from(job_detail.peak))]);
    let (title, peak) = match job_detail.counts {
        Counts::Titles => (Label::TitlesWindow, count()),
        Counts::Items => (Label::SpeedWindow, "--".to_string()),
        Counts::Bytes => (Label::SpeedWindow, peak_rate(canvas.locale(), job_detail.peak)),
    };
    let left = put_right(canvas, Text::Caption, BAR.right(), base, PEAK_ROOM, &peak);
    put(canvas, Text::Caption, BAR.x, base, left - BAR.x - COLUMN_GAP, canvas.label(title));
    chart(canvas, CHART, (&job_detail.history, job_detail.peak), kind_color(colors, job_detail.kind));
}

/// The card and the graph, each drawn alone when changed.
pub(super) const PARTS: [Part<JobPanel>; 2] = [
    Part { area: CARD, is_same: |before, after| before.item == after.item, draw: card_part },
    Part { area: GRAPH_CARD, is_same: is_same_graph, draw: graph_part },
];

/// Whether the graph's history, peak and kind are the same.
fn is_same_graph(before: &JobPanel, after: &JobPanel) -> bool {
    match (&before.item, &after.item) {
        (Some(before), Some(after)) => {
            (&before.history, &before.advice, before.peak, before.kind, before.counts)
                == (&after.history, &after.advice, after.peak, after.kind, after.counts)
        }
        (before, after) => before.is_none() && after.is_none(),
    }
}

/// Whether all but the card and graph match.
pub(super) fn is_same_frame(before: &JobPanel, after: &JobPanel) -> bool {
    let is_named_alike = match (&before.item, &after.item) {
        (Some(before), Some(after)) => (&before.name, &before.version) == (&after.name, &after.version),
        (before, after) => before.is_none() && after.is_none(),
    };
    let is_rest_alike =
        (&before.position, &before.actions, &before.when_done) == (&after.position, &after.actions, &after.when_done);
    before.picker.is_none() && after.picker.is_none() && is_named_alike && is_rest_alike
}

fn card_part(canvas: &mut Canvas, job_panel: &JobPanel) {
    panel(canvas, CARD);
    if let Some(job_detail) = &job_panel.item {
        card(canvas, job_detail);
    }
}

fn graph_part(canvas: &mut Canvas, job_panel: &JobPanel) {
    match &job_panel.item {
        Some(job_detail) => graph(canvas, job_detail),
        None => panel(canvas, GRAPH_CARD),
    }
}

impl Page for JobPanel {
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        let name = self.item.as_ref().map_or((language.text(Label::HeadActivity), ""), |job_detail| {
            (job_detail.name.as_str(), job_detail.version.as_str())
        });
        let position = if self.item.is_some() { self.position.as_str() } else { "" };
        Shape::new(Header::new(name.0, position).fit(Fit::Tail(name.1)), pads(self, language))
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        PARTS.iter().for_each(|part| (part.draw)(canvas, self));
    }

    /// The When done values; the dimmed tabs still answer.
    fn layer(&self) -> Option<Layer<'_>> {
        self.picker.as_ref().map(|picker| Layer::Values { picker, is_modal: false })
    }
}
