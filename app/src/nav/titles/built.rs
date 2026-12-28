//! Every row as last built, and what stays on screen.

use std::sync::Arc;

use server::config::View;
use server::sources;
use server::titles as families;
use server::titles::rows::{self, Row};
use ui::screens::TITLE_LIST_ROWS;

use super::homebrew::Cached;
use super::{State, panel};
use crate::app::App;

/// The last reading, its files gathered from every row.
pub(super) fn known(cached: &Cached, every: &[Row]) -> Cached {
    let files = every.iter().filter_map(Row::file).cloned().collect();
    Cached { files, ..cached.clone() }
}

/// What the list on screen was built from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Built {
    /// Moves with every row of the title list.
    pub(super) stamp: u32,
    /// Moves when a title comes or goes.
    pub(super) turn: u32,
    pub(super) view: View,
    /// Readings of the homebrew files and releases.
    pub(super) homebrew: u32,
    /// Moves with every change of the search.
    pub(super) search: u32,
    /// Someone added a store, whose apps are looked for.
    pub(super) has_added: bool,
}

impl Built {
    /// Whether both hold the same rows, before any narrowing.
    fn lists_as(&self, other: &Built) -> bool {
        let lists = |built: &Built| (built.stamp, built.turn, built.view.order, built.homebrew, built.has_added);
        lists(self) == lists(other)
    }
}

impl State {
    /// What the rows would be built from now.
    fn key(&self, app: &App) -> Built {
        let (stamp, turn) = (app.plat.titles_stamp(), app.plat.titles_turn());
        let (homebrew, search) = (self.homebrew.readings(), self.search.text.stamp());
        Built { stamp, turn, view: self.view, homebrew, search, has_added: !app.stores.list().is_empty() }
    }

    /// Whether the rows lag the title list, as when busy.
    pub fn is_behind(&self, app: &App) -> bool {
        app.plat.knows_titles() && self.built != Some(self.key(app))
    }

    /// Builds every row again; false while no title is listed.
    fn list(&mut self, app: &App, key: &Built) -> bool {
        let facts = app.plat.title_facts();
        // The old list stays shown while a new one loads.
        let read = |all: &[_], is_whole| (families::families(all.to_vec(), &facts), !is_whole);
        let Some((mut found, is_nand_unread)) = app.plat.with_known_titles_now(read) else {
            self.follow_unlisted(app);
            self.keep_listed(app);
            return false;
        };
        self.is_nand_unread = is_nand_unread;
        self.shown.clear();
        let old = std::mem::take(&mut self.every);
        // Files from a new reading, else from the old rows.
        let files = self.homebrew.take_into(&mut self.cached).unwrap_or_else(move || rows::into_files(old));
        sources::apply(&mut found, &self.cached.sourced);
        self.cached.table.programs.apply(&mut found);
        let releases = &self.cached.table.releases.releases;
        let mut every =
            rows::rows(found, files, &self.cached.firms, &self.cached.games.roms, releases, self.view.order);
        // An unread title's app is not told as gone.
        if is_nand_unread {
            self.follow_unlisted(app);
        } else {
            self.follow_apps(&every, key);
        }
        self.judge(&mut every);
        let outdated = if is_nand_unread {
            (key.homebrew > 0).then(|| rows::outdated(&every)).filter(|count| *count > 0)
        } else {
            self.apps.as_ref().map(|apps| {
                (0..apps.len() as u16)
                    .filter(|at| apps.app(*at).is_some_and(|app| app.standing == server::store::Standing::Update))
                    .count()
            })
        };
        // A title that was not read may have an update.
        self.outdated = outdated;
        if self.built.is_some_and(|built| built.turn != key.turn) {
            self.forget();
        }
        if self.built.is_some_and(|built| built.homebrew != key.homebrew) {
            self.large_icon.forget();
        }
        self.played.follow(key.turn);
        self.every_look = every.iter().map(|row| Arc::new(panel::look(row))).collect();
        self.every = every;
        true
    }

    /// Follows the lists; a search or filter only narrows them.
    pub fn follow(&mut self, app: &App) {
        let key = self.key(app);
        if self.built == Some(key) {
            if self.is_nand_unread {
                self.keep_listed(app);
            }
            return;
        }
        if !self.built.is_some_and(|built| built.lists_as(&key)) && !self.list(app, &key) {
            return;
        }
        let search = &self.search.text;
        let kept = rows::narrowed(&self.every, self.view.filter, |row| search.matches(&[row.name()]));
        self.looks = kept.places.iter().filter_map(|place| self.every_look.get(*place).cloned()).collect();
        (self.shown, self.counts) = (kept.rows, kept.counts);
        let is_same_view = self.built.is_some_and(|built| (built.view, built.search) == (key.view, key.search));
        self.built = Some(key);
        if let Some(at) = self.selected.as_ref().and_then(|id| self.shown.iter().position(|row| row.is(id))) {
            // A row named meanwhile leaves the selected one in place.
            if is_same_view {
                self.title.follow(at, self.shown.len(), TITLE_LIST_ROWS);
            } else {
                self.title.jump(at, self.shown.len(), TITLE_LIST_ROWS);
            }
        }
        self.select(self.title.cursor());
    }
}
