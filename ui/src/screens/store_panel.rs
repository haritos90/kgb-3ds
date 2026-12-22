//! The Store's selected row: card, filters and controls.

use super::button::Button;
use super::controls::{self, ROW_TOP};
use super::header::{Fit, Header};
use super::measure::{CHIPS_TOP, TIGHT_GAP};
use super::page::{Page, Shape};
use super::pill::CHIP_PADDING;
use super::pills::{Strip, chip_run};
use super::store_card::{self, CARD};
use super::{card, search, store_game};
use crate::canvas::Canvas;
use crate::lang::{Label, Language, Locale};
use crate::model::{StoreFilter, StoreItem, StorePanel, StoreSection, Touch};

/// Actions after Up and Down.
const ACTION_LIMIT: usize = 3;

fn pads(panel: &StorePanel, language: Language) -> Vec<Button<'_>> {
    controls::with_arrows(&panel.actions, ACTION_LIMIT, ROW_TOP, language)
}

/// The header while no row is selected.
fn head(section: StoreSection) -> Label {
    match section {
        StoreSection::Homebrew => Label::HeadHomebrew,
        StoreSection::Games => Label::HeadGames,
    }
}

fn chip_label(filter: StoreFilter) -> Label {
    match filter {
        StoreFilter::All => Label::ChipAll,
        StoreFilter::Installed => Label::ChipInstalled,
        StoreFilter::Updates => Label::ChipUpdates,
        StoreFilter::New => Label::ChipNew,
        StoreFilter::NotInstalled => Label::ChipNotInstalled,
        StoreFilter::PlayLater => Label::ChipPlayLater,
    }
}

/// Each of the section's chips, by its place.
fn chip_labels(language: Language, section: StoreSection) -> Vec<(usize, &'static str)> {
    StoreFilter::of(section).iter().enumerate().map(|(i, filter)| (i, language.text(chip_label(*filter)))).collect()
}

/// The filters' chips, slid between the arrows.
fn chips(language: Language, panel: &StorePanel) -> Strip<'static> {
    let labels = chip_labels(language, panel.section);
    Strip::slid((CARD.x, CARD.w), CHIPS_TOP, TIGHT_GAP, CHIP_PADDING, &labels, panel.shift)
}

/// Where the chips rest for `filter`, moved from `shift`.
pub fn store_chips_rest(language: Language, (section, filter): (StoreSection, StoreFilter), shift: i32) -> i32 {
    let run = chip_run((CARD.x, CARD.w), TIGHT_GAP, CHIP_PADDING, &chip_labels(language, section));
    run.rest(filter.index(section), shift)
}

/// Whether the chips alone slid between the two.
pub(super) fn is_slid(before: &StorePanel, after: &StorePanel) -> bool {
    let StorePanel { section, item, position, filter, shift, is_searched, actions } = before;
    *shift != after.shift
        && (section, item, position, filter, is_searched, actions)
            == (&after.section, &after.item, &after.position, &after.filter, &after.is_searched, &after.actions)
}

impl Page for StorePanel {
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        let (name, position) = match &self.item {
            Some(item) => (item.name(), self.position.as_str()),
            None => (language.text(head(self.section)), ""),
        };
        let header = Header::new(name, position).until(search::header_end(true)).fit(Fit::Wrap);
        Shape::new(header, pads(self, language))
    }

    /// The row's card, then the filters' chips.
    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        match &self.item {
            Some(StoreItem::App(app)) => store_card::draw(canvas, app),
            Some(StoreItem::Game(game)) => store_game::draw(canvas, game),
            None => card::panel(canvas, CARD),
        }
        chips(canvas.language, self).draw(canvas, Some(self.filter.index(self.section)));
        search::control(canvas, self.is_searched);
    }

    /// A chip between the card and the controls.
    fn touch(&self, language: Language, x: i32, y: i32) -> Option<Touch> {
        search::touch(x, y).or_else(|| chips(language, self).hit((CARD.bottom(), ROW_TOP), x, y))
    }
}
