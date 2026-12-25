//! The marks on the keys that type no character.

use super::super::ink::Shape::{self, Closed, Open, Ring};

/// An arrow up: once outlined, held filled, locked underlined.
const ARROW: &[(f32, f32)] = &[(8.0, 1.5), (14.0, 7.5), (10.5, 7.5), (10.5, 12.0), (5.5, 12.0), (5.5, 7.5), (2.0, 7.5)];
pub(super) const SHIFT: &[Shape] = &[Closed(ARROW)];
/// Strokes close enough to fill the arrow.
pub(super) const SHIFT_ONCE: &[Shape] = &[
    Closed(ARROW),
    Open(&[(6.0, 3.5), (10.0, 3.5)]),
    Open(&[(4.5, 5.0), (11.5, 5.0)]),
    Open(&[(3.0, 6.5), (13.0, 6.5)]),
    Open(&[(5.5, 9.0), (10.5, 9.0)]),
    Open(&[(5.5, 10.5), (10.5, 10.5)]),
];
pub(super) const SHIFT_LOCKED: &[Shape] = &[
    Closed(ARROW),
    Open(&[(6.0, 3.5), (10.0, 3.5)]),
    Open(&[(4.5, 5.0), (11.5, 5.0)]),
    Open(&[(3.0, 6.5), (13.0, 6.5)]),
    Open(&[(5.5, 9.0), (10.5, 9.0)]),
    Open(&[(5.5, 10.5), (10.5, 10.5)]),
    Open(&[(4.5, 14.5), (11.5, 14.5)]),
];
pub(super) const BACKSPACE: &[Shape] = &[
    Closed(&[(5.5, 3.5), (14.5, 3.5), (14.5, 12.5), (5.5, 12.5), (1.5, 8.0)]),
    Open(&[(8.0, 6.0), (12.0, 10.0)]),
    Open(&[(12.0, 6.0), (8.0, 10.0)]),
];
pub(super) const ENTER: &[Shape] =
    &[Open(&[(13.5, 3.0), (13.5, 9.5), (3.0, 9.5)]), Open(&[(6.0, 6.5), (3.0, 9.5), (6.0, 12.5)])];
pub(super) const TAB: &[Shape] = &[
    Open(&[(1.5, 8.0), (11.0, 8.0)]),
    Open(&[(8.0, 5.0), (11.0, 8.0), (8.0, 11.0)]),
    Open(&[(14.0, 4.0), (14.0, 12.0)]),
];
/// Arrows four ways: the page of moves.
pub(super) const MOVES: &[Shape] = &[
    Open(&[(8.0, 1.5), (8.0, 14.5)]),
    Open(&[(1.5, 8.0), (14.5, 8.0)]),
    Open(&[(6.0, 3.5), (8.0, 1.5), (10.0, 3.5)]),
    Open(&[(6.0, 12.5), (8.0, 14.5), (10.0, 12.5)]),
    Open(&[(3.5, 6.0), (1.5, 8.0), (3.5, 10.0)]),
    Open(&[(12.5, 6.0), (14.5, 8.0), (12.5, 10.0)]),
];
/// A hooked arrow back to the left: Undo.
pub(super) const UNDO: &[Shape] = &[
    Open(&[(4.0, 6.0), (10.0, 6.0), (12.5, 7.0), (14.0, 9.0), (14.0, 10.5), (12.5, 12.5), (10.0, 13.5), (6.0, 13.5)]),
    Open(&[(6.5, 3.0), (3.5, 6.0), (6.5, 9.0)]),
];
/// Undo's arrow turned to the right: Redo.
pub(super) const REDO: &[Shape] = &[
    Open(&[(12.0, 6.0), (6.0, 6.0), (3.5, 7.0), (2.0, 9.0), (2.0, 10.5), (3.5, 12.5), (6.0, 13.5), (10.0, 13.5)]),
    Open(&[(9.5, 3.0), (12.5, 6.0), (9.5, 9.0)]),
];
/// A globe: the system keyboard, with every other letter.
pub(super) const SYSTEM: &[Shape] = &[
    Ring((8.0, 8.0), 6.5),
    Open(&[(1.5, 8.0), (14.5, 8.0)]),
    Closed(&[(8.0, 1.5), (10.0, 4.0), (10.8, 8.0), (10.0, 12.0), (8.0, 14.5), (6.0, 12.0), (5.2, 8.0), (6.0, 4.0)]),
];
