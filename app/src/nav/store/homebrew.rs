//! The Homebrew section: the kept table's apps.

use std::sync::Arc;

use server::store::homebrew::{App, Apps, Narrowed, View};
use server::store::{Counts, Filter, Section, Sort};
use ui::screens::STORE_LIST_ROWS;

use super::Chosen;
use crate::nav::RowCursor;

/// The apps shown, and what chose them.
pub struct Homebrew {
    pub chosen: Chosen,
    /// None shows every category.
    pub category: Option<String>,
    pub sort: Sort,
    built: Option<(Arc<Apps>, View)>,
    narrowed: Narrowed,
    /// The app under the cursor, which the cursor follows.
    selected: Option<String>,
}

impl Default for Homebrew {
    fn default() -> Homebrew {
        Homebrew {
            chosen: Chosen::default(),
            category: None,
            sort: Sort::first(Section::Homebrew, Filter::All),
            built: None,
            narrowed: Narrowed::default(),
            selected: None,
        }
    }
}

impl Homebrew {
    fn view(&self) -> View {
        View {
            filter: self.chosen.filter,
            category: self.category.clone(),
            sort: self.sort,
            text: self.chosen.search.text().to_string(),
        }
    }

    /// Narrows `apps` again once they or the view changed.
    pub fn follow(&mut self, apps: Option<&Arc<Apps>>) {
        let Some(apps) = apps else { return };
        let view = self.view();
        let was = self.built.take_if(|(known, shown)| !Arc::ptr_eq(known, apps) || *shown != view);
        if self.built.is_some() {
            return;
        }
        self.narrowed = apps.narrow(&view);
        let is_same_view = was.is_some_and(|(_, shown)| shown == view);
        self.built = Some((apps.clone(), view));
        let total = self.narrowed.shown.len();
        let wanted = self.selected.take();
        if let Some(at) = wanted.and_then(|name| (0..total).find(|at| self.name(*at) == Some(&name))) {
            if is_same_view {
                self.chosen.cursor.follow(at, total, STORE_LIST_ROWS);
            } else {
                self.chosen.cursor.jump(at, total, STORE_LIST_ROWS);
            }
        }
        self.select();
    }

    fn name(&self, at: usize) -> Option<&String> {
        self.app(at).map(|app| &app.release.name)
    }

    /// Keeps the cursor in the list and notes its app.
    pub fn select(&mut self) {
        self.chosen.cursor.fit(self.narrowed.shown.len(), STORE_LIST_ROWS);
        self.selected = self.name(self.chosen.cursor.cursor()).cloned();
    }

    /// Forgets the selected app, as for a new search.
    pub fn go_to_top(&mut self) {
        (self.chosen.cursor, self.selected) = (RowCursor::default(), None);
    }

    /// The app in row `at` of the list.
    pub fn app(&self, at: usize) -> Option<App<'_>> {
        let (apps, _) = self.built.as_ref()?;
        apps.app(*self.narrowed.shown.get(at)?)
    }

    pub fn narrowed(&self) -> &Narrowed {
        &self.narrowed
    }

    /// Rows each filter shows; none before the first reading.
    pub fn counts(&self) -> Option<Counts> {
        self.built.as_ref().map(|_| self.narrowed.counts)
    }

    /// Whether a table is kept; none before the first reading.
    pub fn has_table(&self) -> Option<bool> {
        self.built.as_ref().map(|(apps, _)| !apps.is_empty())
    }

    /// The bytes it holds beside itself and the table.
    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        let Narrowed { shown, categories, .. } = &self.narrowed;
        let names: usize = categories.iter().map(|(name, _)| name.capacity()).sum();
        let apps = self.built.as_ref().map_or_default(|(apps, _)| apps.bytes());
        apps + shown.capacity() * size_of::<u16>() + categories.capacity() * size_of::<(String, usize)>() + names
    }
}
