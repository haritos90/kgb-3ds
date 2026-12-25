//! The selected game's card.

use super::card::panel;
use super::measure::{INSET_LEFT, INSET_RIGHT, TEXT_GAP};
use super::pill::TAG_HEIGHT;
use super::store_card::{ABOUT_LINE, ABOUT_TOPS, BoxRow, CARD, LEFT_END, ROW_TOPS, boxed, maker, status, tags};
use super::writing::{middle_baseline, put};
use crate::canvas::Canvas;
use crate::lang::Label;
use crate::model::{GameDetail, Standing, Tone};
use crate::text::Text;

/// The region, the product code and the day released.
fn release(canvas: &mut Canvas, game: &GameDetail) {
    // An unknown region leaves its row empty.
    let label = if game.region.is_empty() { "" } else { canvas.label(Label::FactRegion) };
    let rows = [
        BoxRow { label, value: &game.region, tone: Tone::Plain },
        BoxRow { label: "", value: &game.product, tone: Tone::Plain },
        BoxRow { label: "", value: &game.day, tone: Tone::Muted },
    ];
    boxed(canvas, &rows);
}

/// The standing, then its title ID or the day listed.
fn standing(canvas: &mut Canvas, game: &GameDetail) {
    let fact = match game.standing {
        Standing::Installed | Standing::NoFiles | Standing::Update => (Label::FactTitleId, &game.title_id),
        Standing::Absent
        | Standing::New
        | Standing::Listed
        | Standing::Missing
        | Standing::NoTitle
        | Standing::Unknown => (Label::FactAdded, &game.added),
    };
    let fact = Some(fact).filter(|(_, value)| !value.is_empty());
    let (left, base) = status(canvas, game.standing, fact.map(|(label, _)| label));
    if let Some((_, value)) = fact {
        put(canvas, Text::Compact, left, base, INSET_RIGHT - left, value);
    }
}

/// Languages, and that nothing downloads, in two columns.
fn about(canvas: &mut Canvas, game: &GameDetail) {
    let rows = [
        (canvas.label(Label::FactLanguages), game.languages.as_str()),
        (canvas.label(Label::FactDownload), canvas.label(Label::ValueNotOffered)),
    ];
    let widest = rows.iter().map(|(label, _)| Text::Caption.width(label)).max().unwrap_or_default();
    let left = INSET_LEFT + widest + TEXT_GAP;
    for ((label, value), top) in rows.into_iter().zip(ABOUT_TOPS).filter(|((_, value), _)| !value.is_empty()) {
        let base = middle_baseline(Text::Detail, top, ABOUT_LINE);
        canvas.text(Text::Caption, INSET_LEFT, base, label);
        put(canvas, Text::Detail, left, base, INSET_RIGHT - left, value);
    }
}

pub(super) fn draw(canvas: &mut Canvas, game: &GameDetail) {
    panel(canvas, CARD);
    maker(canvas, INSET_LEFT, &game.publisher);
    let base = middle_baseline(Text::Value, ROW_TOPS[1], TAG_HEIGHT);
    put(canvas, Text::Value, INSET_LEFT, base, LEFT_END - INSET_LEFT, &game.kind);
    tags(canvas, (INSET_LEFT, 2), &game.tags);
    release(canvas, game);
    standing(canvas, game);
    about(canvas, game);
}
