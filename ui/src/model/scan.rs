//! The scan screen: the camera's picture and what to do.

use std::sync::Arc;

use super::{Command, Line};

/// The camera's live picture; a read code is outlined.
#[derive(Clone, PartialEq, Debug)]
pub struct Viewfinder {
    /// The whole top screen as RGB565 rows; none at first.
    pub picture: Option<Arc<[u16]>>,
    /// A read code's corners, clockwise from its top left.
    pub outline: Option<[Corner; 4]>,
}

/// A pixel of the top screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Corner {
    pub x: i32,
    pub y: i32,
}

/// The touch screen while the camera looks.
#[derive(Clone, PartialEq, Debug)]
pub struct ScanCard {
    pub title: String,
    /// What to do.
    pub aim: String,
    /// What the reader said last; empty before it said anything.
    pub hint: Line,
    pub cancel: Command,
}
