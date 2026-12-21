//! What lights while it is held down.

use super::{Key, Tab};

/// A lone key, a touched tab or a keyboard key.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Held {
    Key(Key),
    Tab(Tab),
    /// A spot of the keyboard, by place in its spots.
    Spot(usize),
}

impl Held {
    pub fn key(self) -> Option<Key> {
        match self {
            Held::Key(key) => Some(key),
            Held::Tab(_) | Held::Spot(_) => None,
        }
    }
}
