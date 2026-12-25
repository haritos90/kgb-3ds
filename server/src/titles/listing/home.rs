//! Which listed DS-type apps HOME Menu shows.

use super::Listing;
use crate::lock::LockExt;
use crate::platform::Title;
use crate::title_id::Kind;

fn is_ds_app(title: &Title) -> bool {
    Kind::of(title.id) == Kind::DsiWare
}

impl Listing {
    pub fn has_ds_apps(&self) -> bool {
        self.held.locked().titles.iter().any(is_ds_app)
    }

    /// Takes what HOME Menu's list says of each.
    pub fn set_home(&self, is_shown: impl Fn(u64) -> Option<bool>) {
        let mut held = self.held.locked();
        held.titles.iter_mut().filter(|title| is_ds_app(title)).for_each(|title| title.on_home = is_shown(title.id));
    }
}
