//! Icons drawn smaller than they are stored.

use crate::canvas::Canvas;
use crate::picture::Shrink;

/// The largest result side.
const MAX_SIDE: usize = 32;

/// A square icon averaged down to `to` pixels a side.
pub fn shrink(icon: &[u16], from: usize, to: usize) -> Option<Vec<u16>> {
    let is_square = icon.len() == from * from && (1..=MAX_SIDE).contains(&to);
    is_square.then(|| Shrink::new(icon, (from, from), (to, to)).pixels())
}

/// Draws a square smaller; false on another size.
pub(super) fn scaled(canvas: &mut Canvas, (x, y): (i32, i32), icon: &[u16], (from, to): (usize, usize)) -> bool {
    let Some(small) = shrink(icon, from, to) else { return false };
    canvas.blit(x, y, to as i32, &small);
    true
}
