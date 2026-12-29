//! The Store tab: its two sections, their cards and pages.

use ui::lang::Label;
use ui::model::controls::store::{OPTIONS, PLATFORM, SHOTS, STORE, VIEW};
use ui::model::{
    Action, Bottom, BottomScreen, Focus, Hint, Key, List, StoreCheck, StoreFilter, StoreItem, StoreList, StorePanel,
    StoreRow, StoreSection, Tab, Top, TopScreen,
};
use ui::screens::{store_chips_rest, store_pills_rest};

use super::lists::lone;
use super::{fill, hints, language, own, text};

mod added;
mod adding;
mod apps;
mod games;
mod later;
mod pages;
mod platforms;
mod questions;
mod removals;
mod sheets;
mod types;

/// A section's list as the app builds it.
#[derive(Clone)]
struct Listing {
    section: StoreSection,
    rows: Vec<StoreRow>,
    cursor: Option<usize>,
    /// Where the window of rows starts in the whole list.
    first: usize,
    total: usize,
    summary: String,
    search: String,
    check: StoreCheck,
    is_narrowed: bool,
    has_table: bool,
    filter: StoreFilter,
    /// By filter, in the section's order; empty while unread.
    counts: Vec<usize>,
    focus: Focus,
}

impl Listing {
    /// No table kept, under `check`.
    fn unchecked(self, check: StoreCheck) -> Listing {
        Listing { check, has_table: false, ..self.unmatched(StoreFilter::All, 0) }
    }

    /// The first reading has not answered.
    fn unread(self) -> Listing {
        Listing { counts: Vec::new(), ..self.unchecked(StoreCheck::Reading) }
    }

    /// A kept table whose rows `filter` leaves out.
    fn unmatched(self, filter: StoreFilter, all: usize) -> Listing {
        let mut counts = vec![0; self.counts.len()];
        counts[0] = all;
        Listing { rows: Vec::new(), cursor: None, first: 0, total: 0, filter, counts, ..self }
    }

    /// The list screen, pills rested as the app does.
    fn top(self) -> TopScreen {
        let chosen = (self.section, self.filter);
        let shift = store_pills_rest(language().locale(), chosen, &self.counts, &self.search, 0);
        let hints = list_hints(self.section, !self.search.is_empty());
        let body = StoreList {
            section: self.section,
            title: String::new(),
            summary: self.summary,
            search: self.search,
            check: self.check,
            is_narrowed: self.is_narrowed,
            has_table: self.has_table,
            filter: self.filter,
            shelves: Vec::new(),
            shelf_at: 0,
            shift,
            focus: self.focus,
            counts: self.counts,
            rows: List { rows: self.rows, cursor: self.cursor, first: self.first, total: self.total },
        };
        TopScreen { hints, ..lone(Top::Store(body)) }
    }

    /// The list under an open menu or View.
    fn under(self, focus: Focus) -> TopScreen {
        TopScreen { hints: choose_back(), ..Listing { focus, ..self }.top() }
    }
}

/// The key line: Options, then Clear search or Store/Platform.
fn list_hints(section: StoreSection, is_searched: bool) -> Vec<Hint> {
    let hint = |key: Key, label: Label| Hint::new(vec![key], text(label));
    let second = if is_searched {
        hint(Key::B, Label::ControlClearSearch)
    } else {
        let switch = if section == StoreSection::Homebrew { STORE } else { PLATFORM };
        hint(switch.key, switch.label)
    };
    vec![hint(OPTIONS.key, OPTIONS.label), second]
}

/// The bottom line while a menu or View is open.
fn choose_back() -> Vec<Hint> {
    hints(&[(&[Key::A], &text(Label::HintChoose)), (&[Key::B], &text(Label::HintBack))])
}

/// A page of the Homebrew tab.
fn on_homebrew(body: Bottom) -> BottomScreen {
    BottomScreen { tab: Tab::Homebrew, body, prompt: None, flow: None, held: None }
}

/// A page of the Store tab.
fn on_store(body: Bottom) -> BottomScreen {
    BottomScreen { tab: Tab::Store, body, prompt: None, flow: None, held: None }
}

/// The card's screen, the chips rested as the app does.
fn panel((section, filter): (StoreSection, StoreFilter), item: Option<StoreItem>, position: &str) -> BottomScreen {
    let shift = store_chips_rest(language(), (section, filter), 0);
    let action = |binding, is_primary, is_enabled| Action { binding, is_primary, is_enabled };
    let has_app = matches!(item, Some(StoreItem::App(_)));
    let actions = vec![action(OPTIONS, true, true), action(SHOTS, false, has_app), action(VIEW, false, true)];
    let position = own(position);
    let is_searched = false;
    let body = Bottom::StorePanel(Box::new(StorePanel {
        section,
        title: String::new(),
        item,
        position,
        filter,
        shelves: Vec::new(),
        shelf_at: 0,
        shift,
        is_searched,
        actions,
    }));
    if section == StoreSection::Games { on_store(body) } else { on_homebrew(body) }
}

/// `screen` during a search, which the header's cross clears.
fn searched(mut screen: BottomScreen) -> BottomScreen {
    match &mut screen.body {
        Bottom::StorePanel(panel) => panel.is_searched = true,
        Bottom::AddedStore(added) => added.panel.is_searched = true,
        _ => {}
    }
    screen
}

/// Such as "1,903 of 4,182".
fn at(place: usize, total: usize) -> String {
    let count = |number: usize| language().locale().marks.count(number as u64);
    fill(Label::PositionOf, &[&count(place), &count(total)])
}

/// A sort's name and arrow, as the strip shows it.
fn summary(key: Label, is_rising: bool) -> String {
    let order = if is_rising { Label::ViewOrderAscending } else { Label::ViewOrderDescending };
    fill(order, &[&text(key)])
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    [
        added::tops(),
        adding::tops(),
        apps::tops(),
        games::tops(),
        later::tops(),
        pages::tops(),
        platforms::tops(),
        questions::tops(),
        sheets::tops(),
        removals::tops(),
        types::tops(),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    [
        added::bottoms(),
        adding::bottoms(),
        apps::bottoms(),
        games::bottoms(),
        later::bottoms(),
        pages::bottoms(),
        platforms::bottoms(),
        questions::bottoms(),
        sheets::bottoms(),
        removals::bottoms(),
        types::bottoms(),
    ]
    .into_iter()
    .flatten()
    .collect()
}
