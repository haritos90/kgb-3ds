//! The question before a file in NAND's memory opens.

use server::storage;
use ui::model::Prompt;

use super::super::looks::Item;
use super::super::{Ask, State};
use crate::app::App;
use crate::nav::nand;

/// A file in NAND's memory, asked about before it opens.
pub struct Entering {
    item: Item,
}

impl Entering {
    #[cfg(test)]
    pub(in crate::nav) fn for_test(path: &str) -> Entering {
        Entering { item: Item { path: path.into(), size: 0, is_folder: false } }
    }

    pub fn prompt(&self) -> Prompt {
        nand::edit(self.item.name())
    }
}

impl State {
    /// Opens `item`; one in NAND's memory asks first.
    pub(in crate::nav) fn begin_edit(&mut self, app: &App, item: Item) -> Option<Ask> {
        if storage::is_on_nand(&item.path) && app.storages.has_nand() {
            return Some(Ask::EditNand(Entering { item }));
        }
        self.edit_text(item);
        None
    }

    /// Opens what the question asked about.
    pub(in crate::nav) fn enter_edit(&mut self, entering: Entering) {
        self.edit_text(entering.item);
    }
}
