//! A second look at each module, for blurred pictures.

use super::geometry::Point;
use super::threshold::Levels;

/// Blur pulls a module towards its neighbours; this pushes back.
const STRENGTH: f32 = 0.75;

/// The picture and its levels, as one pass reads them.
pub struct Shades<'a> {
    pub pixels: &'a [u8],
    pub width: usize,
    pub height: usize,
    pub levels: &'a Levels,
    /// Whether dark pixels are the code's dark modules.
    pub dark: bool,
}

impl Shades<'_> {
    /// How much darker than its level `point` is.
    pub fn darkness(&self, point: Point) -> f32 {
        let (last_column, last_row) = (self.width - 1, self.height - 1);
        let (x, y) = ((point.x - 0.5).max(0.0), (point.y - 0.5).max(0.0));
        let (left, top) = ((x as usize).min(last_column), (y as usize).min(last_row));
        let (right, bottom) = ((left + 1).min(last_column), (top + 1).min(last_row));
        let (along, down) = ((x - left as f32).clamp(0.0, 1.0), (y - top as f32).clamp(0.0, 1.0));
        let at = |column: usize, row: usize| f32::from(self.pixels[row * self.width + column]);
        let upper = at(left, top) + (at(right, top) - at(left, top)) * along;
        let lower = at(left, bottom) + (at(right, bottom) - at(left, bottom)) * along;
        let shade = upper + (lower - upper) * down;
        let level = f32::from(self.levels.level_at(left, top));
        if self.dark { level - shade } else { shade - level }
    }
}

/// Whether module `x` of the middle row is dark, sharpened.
pub fn is_dark(rows: [&[f32]; 3], x: usize, first_row: bool, last_row: bool) -> bool {
    let [above, middle, below] = rows;
    let beside = [x.checked_sub(1).map(|left| middle[left]), middle.get(x + 1).copied()];
    let vertical = [(!first_row).then(|| above[x]), (!last_row).then(|| below[x])];
    let (sum, count) =
        beside.into_iter().chain(vertical).flatten().fold((0.0, 0.0), |(sum, count), shade| (sum + shade, count + 1.0));
    let centre = middle[x];
    let mean = if count > 0.0 { sum / count } else { centre };
    centre + STRENGTH * (centre - mean) > 0.0
}
