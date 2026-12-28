//! The selected game's card.

use super::card::panel;
use super::ink;
use super::measure::{INSET_LEFT, INSET_RIGHT, MARK_SIDE, TEXT_GAP, TIGHT_GAP};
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

/// Languages or collection, and platform, in two columns.
#[optimize(size)]
fn about(canvas: &mut Canvas, game: &GameDetail) {
    let first = if !game.languages.is_empty() || game.collection.is_empty() {
        (canvas.label(Label::FactLanguages), game.languages.as_str())
    } else {
        (canvas.label(Label::FactCollection), game.collection.as_str())
    };
    let rows = [first, (canvas.label(Label::FactPlatform), game.platform.as_str())];
    let widest = rows.iter().map(|(label, _)| Text::Caption.width(label)).max().unwrap_or_default();
    let left = INSET_LEFT + widest + TEXT_GAP;
    for ((label, value), top) in rows.into_iter().zip(ABOUT_TOPS).filter(|((_, value), _)| !value.is_empty()) {
        let base = middle_baseline(Text::Detail, top, ABOUT_LINE);
        canvas.text(Text::Caption, INSET_LEFT, base, label);
        put(canvas, Text::Detail, left, base, INSET_RIGHT - left, value);
    }
}

/// Game kind, or critic rating beside quiet popularity note.
#[optimize(size)]
fn kind_or_rating(canvas: &mut Canvas, game: &GameDetail) {
    let y = ROW_TOPS[1];
    let mut left = INSET_LEFT;
    if !game.rating.is_empty() {
        ink::icon(canvas, ink::STAR, left, y + (TAG_HEIGHT - MARK_SIDE) / 2, MARK_SIDE, canvas.palette.text);
        left += MARK_SIDE + TIGHT_GAP;
        let base = middle_baseline(Text::Value, y, TAG_HEIGHT);
        left = put(canvas, Text::Value, left, base, LEFT_END - left, &game.rating);
        if !game.kind.is_empty() && left + TEXT_GAP < LEFT_END {
            let note_base = middle_baseline(Text::Caption, y, TAG_HEIGHT);
            put(canvas, Text::Caption, left + TEXT_GAP, note_base, LEFT_END - left - TEXT_GAP, &game.kind);
        }
        return;
    }
    let base = middle_baseline(Text::Value, y, TAG_HEIGHT);
    put(canvas, Text::Value, left, base, LEFT_END - left, &game.kind);
}

#[optimize(size)]
pub(super) fn draw(canvas: &mut Canvas, game: &GameDetail) {
    panel(canvas, CARD);
    maker(canvas, INSET_LEFT, &game.publisher);
    kind_or_rating(canvas, game);
    tags(canvas, (INSET_LEFT, 2), &game.tags);
    release(canvas, game);
    standing(canvas, game);
    about(canvas, game);
}
