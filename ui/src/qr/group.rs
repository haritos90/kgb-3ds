//! Threes of finder patterns that could be one code's corners.

use super::finder::Finder;
use super::geometry::Point;

/// Codes tried per picture, at most.
pub const MAX_ATTEMPTS: usize = 8;
/// The widest spread of module sizes within one code.
const MAX_SIZE_RATIO: f32 = 2.5;
/// The longer side over the shorter, allowing for tilt.
const MAX_SIDE_RATIO: f32 = 2.0;
/// The corner's cosine may stray this far from square.
const MAX_COSINE: f32 = 0.5;
/// Sine between a side and the finders' edges.
const MAX_EDGE_SINE: f32 = 0.4;
/// Modules between finder centres: version 1 to 40, with slack.
const MIN_SPAN_MODULES: f32 = 10.0;
const MAX_SPAN_MODULES: f32 = 190.0;
/// Threes costing at most this go first, most central first.
const SOUND_COST: f32 = 1.0;

/// Finder indices: the corner, the top one, the side one.
#[derive(Clone, Copy, Debug, Default)]
pub struct Three {
    pub corner: usize,
    pub across: usize,
    pub down: usize,
    rank: f32,
}

/// The smallest sine between `side` and the finder's edges.
fn edge_sine(finder: &Finder, side: Point) -> f32 {
    let [first, second, third, _] = finder.corners;
    let length = side.length();
    [second - first, third - second]
        .iter()
        .map(|edge| (edge.cross(side) / (edge.length() * length)).abs())
        .fold(f32::INFINITY, f32::min)
}

/// Cost of `corner`, `one`, `two` as one code, if possible.
fn cost(finders: &[Finder], corner: usize, one: usize, two: usize, middle: Point, reach: f32) -> Option<Three> {
    let (at, first, second) = (finders[corner], finders[one], finders[two]);
    let sizes = [at.module, first.module, second.module];
    let largest = sizes.iter().copied().fold(0.0, f32::max);
    let smallest = sizes.iter().copied().fold(f32::INFINITY, f32::min);
    let (to_one, to_two) = (first.centre - at.centre, second.centre - at.centre);
    let (long, short) = (to_one.length().max(to_two.length()), to_one.length().min(to_two.length()));
    let cosine = to_one.dot(to_two) / (long * short);
    let span = short / largest;
    let fits = largest <= MAX_SIZE_RATIO * smallest
        && long <= MAX_SIDE_RATIO * short
        && cosine.abs() <= MAX_COSINE
        && (MIN_SPAN_MODULES..=MAX_SPAN_MODULES * largest / smallest).contains(&span);
    if !fits || !span.is_finite() {
        return None;
    }
    let edges = [(at, to_one), (at, to_two), (first, to_one), (second, to_two)];
    let sines = edges.map(|(finder, side)| edge_sine(&finder, side));
    if sines.iter().any(|sine| *sine > MAX_EDGE_SINE || sine.is_nan()) {
        return None;
    }
    let off_centre = (((first.centre + second.centre) * 0.5 - middle).length() / reach).min(1.0);
    let cost = cosine.abs() + (long / short).ln() + (largest / smallest).ln() + sines.iter().sum::<f32>();
    let rank = if cost <= SOUND_COST { off_centre } else { 1.0 + cost };
    let (across, down) = if to_one.cross(to_two) > 0.0 { (one, two) } else { (two, one) };
    Some(Three { corner, across, down, rank })
}

/// The likeliest threes, best first, into `out`; gives how many.
pub fn threes(finders: &[Finder], width: usize, height: usize, out: &mut [Three; MAX_ATTEMPTS]) -> usize {
    let middle = Point::new(width as f32 / 2.0, height as f32 / 2.0);
    let reach = middle.length().max(1.0);
    let mut count = 0;
    let count_all = finders.len();
    for corner in 0..count_all {
        for one in 0..count_all {
            for two in one + 1..count_all {
                if one == corner || two == corner {
                    continue;
                }
                let Some(three) = cost(finders, corner, one, two, middle, reach) else { continue };
                let place = out[..count].iter().position(|kept| kept.rank > three.rank).unwrap_or(count);
                if place < MAX_ATTEMPTS {
                    out[place..].rotate_right(1);
                    out[place] = three;
                    count = (count + 1).min(MAX_ATTEMPTS);
                }
            }
        }
    }
    count
}
