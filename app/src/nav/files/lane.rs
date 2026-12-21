//! What a browsing job hands back, one at a time.

use server::files::{Detail, Wanted};

use super::looks::{Item, Look, Shown, Unshown};

/// What a finished look or picture job hands back.
pub enum Done {
    Look { item: Item, look: Look },
    Picture { item: Item, shown: Result<Shown, Unshown> },
}

/// What a finished cancellable detail micro-batch hands back.
pub(super) struct DetailsDone {
    pub generation: u64,
    pub folder: String,
    pub found: Vec<Detail>,
    pub wanted: Wanted,
}

pub type Lane = crate::nav::lane::Lane<Done>;
