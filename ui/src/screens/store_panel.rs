//! The Store's selected row: card, filters and controls.

use super::button::Button;
use super::controls::{self, ROW_TOP};
use super::header::{Fit, Header};
use super::measure::{CHIPS_TOP, TIGHT_GAP};
use super::page::{Page, Shape};
use super::pills::{Strip, chip_run};
use super::store_card::{self, CARD};
use super::{card, search, store_game};
use crate::canvas::Canvas;
use crate::lang::{Label, Language, Locale};
use crate::model::{AddedPanel, StoreFilter, StoreItem, StorePanel, StoreSection, Touch};

/// Beside a chip's text; Homebrew's five fit the row.
const PADDING: i32 = 6;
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

pub(super) fn chip_label(filter: StoreFilter) -> Label {
    match filter {
        StoreFilter::All => Label::ChipAll,
        StoreFilter::Installed => Label::ChipInstalled,
        StoreFilter::Updates => Label::ChipUpdates,
        StoreFilter::New => Label::ChipNew,
        StoreFilter::Essentials => Label::ChipEssentials,
        StoreFilter::NotInstalled => Label::ChipNotInstalled,
        StoreFilter::PlayLater => Label::ChipPlayLater,
    }
}

/// Each filter's chip, by its place.
fn chip_labels(language: Language, filters: &[StoreFilter]) -> Vec<(usize, &'static str)> {
    filters.iter().enumerate().map(|(i, filter)| (i, language.text(chip_label(*filter)))).collect()
}

/// The filters' chips, slid between the arrows.
fn chips(language: Language, panel: &StorePanel, filters: &[StoreFilter]) -> Strip<'static> {
    let labels = chip_labels(language, filters);
    Strip::slid((CARD.x, CARD.w), CHIPS_TOP, TIGHT_GAP, PADDING, &labels, panel.shift)
}

/// Dynamic shelf chips, slid between the arrows.
#[optimize(size)]
fn shelf_chips<'a>(panel: &'a StorePanel) -> Strip<'a> {
    let labels: Vec<(usize, &'a str)> = panel.shelves.iter().enumerate().map(|(i, name)| (i, name.as_str())).collect();
    Strip::slid((CARD.x, CARD.w), CHIPS_TOP, TIGHT_GAP, PADDING, &labels, panel.shift)
}

/// Where the chips rest for `filter`, moved from `shift`.
pub fn store_chips_rest(language: Language, (section, filter): (StoreSection, StoreFilter), shift: i32) -> i32 {
    rest(language, StoreFilter::of(section), filter, shift)
}

/// Where dynamic shelf chips rest for shelf `at`.
#[optimize(size)]
pub fn store_shelf_chips_rest(shelves: &[String], at: usize, shift: i32) -> i32 {
    let labels: Vec<(usize, &str)> = shelves.iter().enumerate().map(|(i, name)| (i, name.as_str())).collect();
    chip_run((CARD.x, CARD.w), TIGHT_GAP, PADDING, &labels).rest(at, shift)
}

/// As `store_chips_rest`, over an added store's filters.
pub fn added_chips_rest(language: Language, filter: StoreFilter, shift: i32) -> i32 {
    rest(language, StoreFilter::ADDED, filter, shift)
}

fn rest(language: Language, filters: &[StoreFilter], filter: StoreFilter, shift: i32) -> i32 {
    let run = chip_run((CARD.x, CARD.w), TIGHT_GAP, PADDING, &chip_labels(language, filters));
    run.rest(filters.iter().position(|own| *own == filter).unwrap_or_default(), shift)
}

/// Whether the chips alone slid between the two.
#[optimize(size)]
pub(super) fn is_slid(before: &StorePanel, after: &StorePanel) -> bool {
    let StorePanel { section, title, item, position, filter, shelves, shelf_at, shift, is_searched, actions } = before;
    *shift != after.shift
        && (section, title, item, position, filter, shelves, shelf_at, is_searched, actions)
            == (
                &after.section,
                &after.title,
                &after.item,
                &after.position,
                &after.filter,
                &after.shelves,
                &after.shelf_at,
                &after.is_searched,
                &after.actions,
            )
}

/// The row's name, else `rest`, over the controls.
fn shape_of<'a>(panel: &'a StorePanel, rest: &'a str, language: Language) -> Shape<'a> {
    let name = panel.item.as_ref().map_or(rest, StoreItem::name);
    let header = Header::new(name, &panel.position).until(search::header_end(true)).fit(Fit::Wrap);
    Shape::new(header, pads(panel, language))
}

/// The chips of `filters`, and the header's search.
#[optimize(size)]
fn finders(canvas: &mut Canvas, panel: &StorePanel, filters: &[StoreFilter]) {
    if panel.shelves.is_empty() {
        chips(canvas.language, panel, filters).draw(canvas, Some(panel.filter.index(panel.section)));
    } else {
        shelf_chips(panel).draw(canvas, Some(panel.shelf_at));
    }
    search::control(canvas, panel.is_searched);
}

/// The search, or a chip between card and controls.
#[optimize(size)]
fn finder_at(panel: &StorePanel, filters: &[StoreFilter], language: Language, x: i32, y: i32) -> Option<Touch> {
    let hit = if panel.shelves.is_empty() {
        chips(language, panel, filters).hit((CARD.bottom(), ROW_TOP), x, y)
    } else {
        shelf_chips(panel).hit((CARD.bottom(), ROW_TOP), x, y)
    };
    search::touch(x, y).or(hit)
}

impl Page for StorePanel {
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        let rest = if self.title.is_empty() { language.text(head(self.section)) } else { self.title.as_str() };
        shape_of(self, rest, language)
    }

    /// The row's card, then the filters' chips.
    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        match &self.item {
            Some(StoreItem::App(app)) => store_card::draw(canvas, app, ""),
            Some(StoreItem::Game(game)) => store_game::draw(canvas, game),
            None => card::panel(canvas, CARD),
        }
        finders(canvas, self, StoreFilter::of(self.section));
    }

    fn touch(&self, language: Language, x: i32, y: i32) -> Option<Touch> {
        finder_at(self, StoreFilter::of(self.section), language, x, y)
    }
}

impl Page for AddedPanel {
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        shape_of(&self.panel, &self.store.name, language)
    }

    /// The app's card, else the store's own.
    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        match &self.panel.item {
            Some(StoreItem::App(app)) => store_card::draw(canvas, app, &self.twin),
            _ => store_card::store(canvas, &self.store),
        }
        finders(canvas, &self.panel, StoreFilter::ADDED);
    }

    fn touch(&self, language: Language, x: i32, y: i32) -> Option<Touch> {
        finder_at(&self.panel, StoreFilter::ADDED, language, x, y)
    }
}
