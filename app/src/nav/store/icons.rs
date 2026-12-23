//! The apps' icons, read for the rows near the view.

use std::sync::Arc;

use server::homebrew::icons::{ICON_SIDE, Icons};
use server::platform::Fs;
use ui::model::{Icon, StoreSection};
use ui::palette::ThemePalette;
use ui::picture;
use ui::screens::{STORE_LIST_ROWS, list_icon};

use super::State;
use crate::app::App;
use crate::nav::Lane;

/// One app's icon as a row and a card draw it.
struct Look {
    name: String,
    row: Option<Icon>,
    card: Option<Icon>,
}

/// The icons' file, and the colour behind see-through parts.
#[derive(Clone)]
struct Origin {
    icons: Arc<Icons>,
    behind: u32,
}

impl Origin {
    fn is(&self, other: &Origin) -> bool {
        Arc::ptr_eq(&self.icons, &other.icons) && self.behind == other.behind
    }

    fn look(&self, fs: &dyn Fs, name: String) -> Look {
        let side = ICON_SIDE as i32;
        let picture = self.icons.png(fs, &name).and_then(|png| picture::decode(&png, self.behind).ok());
        let pixels = picture.as_ref().filter(|picture| picture.is_size((side, side))).map(|picture| picture.pixels());
        Look { row: pixels.and_then(list_icon), card: pixels.map(Icon::from), name }
    }
}

/// The icons of the rows shown and those beside them.
#[derive(Default)]
pub struct RowIcons {
    origin: Option<Origin>,
    kept: Vec<Look>,
    lane: Lane<(Origin, Vec<Look>)>,
}

impl RowIcons {
    /// Reads the next of `near`, the soonest needed first.
    fn follow(&mut self, app: &App, near: &[&String]) {
        let behind = app.state.settings().theme.palette().frame;
        let origin = Origin { icons: app.homebrew.brought.icons.get(), behind };
        if !self.origin.as_ref().is_some_and(|known| known.is(&origin)) {
            self.kept.clear();
        }
        if let Some((read_from, looks)) = self.lane.take()
            && read_from.is(&origin)
        {
            self.kept.extend(looks);
        }
        self.kept.retain(|look| near.contains(&&look.name));
        let is_due = |name: &&&String| self.look(name).is_none() && origin.icons.has(name);
        let due: Vec<String> = near.iter().filter(is_due).take(STORE_LIST_ROWS).map(|name| (*name).clone()).collect();
        self.origin = Some(origin.clone());
        if due.is_empty() || !self.lane.is_free() {
            return;
        }
        let fs = app.sd.clone();
        self.lane.start(app, move || {
            let looks = due.into_iter().map(|name| origin.look(fs.as_ref(), name)).collect();
            (origin, looks)
        });
    }

    fn look(&self, name: &str) -> Option<&Look> {
        self.kept.iter().find(|look| look.name == name)
    }

    /// `of` a look; without pixels while it is being read.
    fn icon(&self, name: &str, of: impl Fn(&Look) -> Option<Icon>) -> Option<Icon> {
        let is_coming = || self.origin.as_ref().is_some_and(|origin| origin.icons.has(name));
        self.look(name).map_or_else(|| is_coming().then(Icon::default), of)
    }

    /// The icon a row of the list draws.
    pub fn row(&self, name: &str) -> Option<Icon> {
        self.icon(name, |look| look.row.clone())
    }

    /// The icon its card draws; without pixels when it has none.
    pub fn card(&self, name: &str) -> Icon {
        self.icon(name, |look| look.card.clone()).unwrap_or_default()
    }
}

impl State {
    /// Whether the apps listed may have icons.
    pub(super) fn has_icons(&self) -> bool {
        self.section == StoreSection::Homebrew && self.added.id().is_none()
    }

    /// Follows the list: its rows, those after, those before.
    pub(super) fn follow_icons(&mut self, app: &App) {
        if !self.has_icons() {
            return;
        }
        let first = self.homebrew.chosen.cursor.first();
        let before = first.saturating_sub(STORE_LIST_ROWS)..first;
        let near = (first..first + 2 * STORE_LIST_ROWS).chain(before);
        let near: Vec<&String> = near.filter_map(|at| self.homebrew.app(at)).map(|app| &app.release.name).collect();
        self.icons.follow(app, &near);
    }
}
