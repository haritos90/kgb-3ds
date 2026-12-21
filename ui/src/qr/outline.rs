//! A finder ring's outer corners, where its fitted edges meet.

use super::fill::{Map, Region};
use super::geometry::Point;
use super::threshold::Cell;

/// Edge pixels within this many modules of corners are skipped.
const CORNER_GUARD: f32 = 0.7;
/// Fewest pixels an edge's line is fitted to.
const MIN_EDGE_PIXELS: f64 = 3.0;
/// Fitted corners this many modules from the rough are refused.
const MAX_CORNER_SHIFT: f32 = 1.5;
const REFITS: usize = 2;
/// Modules across a finder and across its stone.
const FINDER_SIDE: f32 = 7.0;
const STONE_SIDE: f32 = 3.0;
/// The most a correction for swelling may scale the corners.
const MIN_SWELL: f32 = 0.75;
const MAX_SWELL: f32 = 1.25;

/// Sums for a least-squares line through points.
#[derive(Clone, Copy, Default)]
struct Line {
    count: f64,
    sum_x: f64,
    sum_y: f64,
    sum_xx: f64,
    sum_xy: f64,
    sum_yy: f64,
}

/// A line as `normal . point = offset`.
#[derive(Clone, Copy)]
struct Edge {
    normal: (f64, f64),
    offset: f64,
}

impl Line {
    fn add(&mut self, point: Point) {
        let (x, y) = (f64::from(point.x), f64::from(point.y));
        self.count += 1.0;
        self.sum_x += x;
        self.sum_y += y;
        self.sum_xx += x * x;
        self.sum_xy += x * y;
        self.sum_yy += y * y;
    }

    /// The best line, moved half a pixel away from `centre`.
    fn edge(&self, centre: Point) -> Option<Edge> {
        if self.count < MIN_EDGE_PIXELS {
            return None;
        }
        let (x, y) = (self.sum_x / self.count, self.sum_y / self.count);
        let spread_xx = self.sum_xx / self.count - x * x;
        let spread_xy = self.sum_xy / self.count - x * y;
        let spread_yy = self.sum_yy / self.count - y * y;
        let angle = 0.5 * (2.0 * spread_xy).atan2(spread_xx - spread_yy);
        let mut normal = (-angle.sin(), angle.cos());
        if normal.0 * (x - f64::from(centre.x)) + normal.1 * (y - f64::from(centre.y)) < 0.0 {
            normal = (-normal.0, -normal.1);
        }
        // Pixel centres sit half a pixel inside the edge.
        Some(Edge { normal, offset: normal.0 * x + normal.1 * y + 0.5 })
    }
}

fn meet(one: Edge, two: Edge) -> Option<Point> {
    let determinant = one.normal.0 * two.normal.1 - one.normal.1 * two.normal.0;
    if determinant.abs() < 1e-6 {
        return None;
    }
    let x = (one.offset * two.normal.1 - two.offset * one.normal.1) / determinant;
    let y = (one.normal.0 * two.offset - two.normal.0 * one.offset) / determinant;
    Some(Point::new(x as f32, y as f32))
}

/// Distance from `point` to the segment from `start` to `end`.
fn to_segment(point: Point, start: Point, end: Point) -> f32 {
    let along = end - start;
    let share = ((point - start).dot(along) / along.dot(along).max(f32::EPSILON)).clamp(0.0, 1.0);
    (point - (start + along * share)).length()
}

/// The region's pixel centres.
fn pixels<'a>(map: &'a Map, region: &Region, label: Cell) -> impl Iterator<Item = (usize, usize)> + 'a {
    let (left, right) = (usize::from(region.left), usize::from(region.right));
    let rows = usize::from(region.top)..=usize::from(region.bottom);
    rows.flat_map(move |y| (left..=right).map(move |x| (x, y))).filter(move |(x, y)| map.at(*x, *y) == label)
}

fn centre_of((x, y): (usize, usize)) -> Point {
    Point::new(x as f32 + 0.5, y as f32 + 0.5)
}

/// Rough corners: the farthest pixel, its opposite, then the sides'.
fn rough(map: &Map, region: &Region, label: Cell, centre: Point) -> [Point; 4] {
    let farthest = |from: Point| {
        let points = pixels(map, region, label).map(centre_of);
        points.max_by(|one, two| (*one - from).length().total_cmp(&(*two - from).length())).unwrap_or(from)
    };
    let first = farthest(centre);
    let opposite = farthest(first);
    let line = opposite - first;
    let side = |point: &Point| line.cross(*point - first);
    let points = || pixels(map, region, label).map(centre_of);
    let one = points().max_by(|left, right| side(left).total_cmp(&side(right))).unwrap_or(centre);
    let other = points().min_by(|left, right| side(left).total_cmp(&side(right))).unwrap_or(centre);
    [first, one, opposite, other]
}

/// Whether a pixel lies on the ring's outer boundary.
fn is_outer(map: &Map, (x, y): (usize, usize), label: Cell, centre: Point) -> bool {
    let here = (centre_of((x, y)) - centre).length();
    let neighbours = [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)];
    neighbours.into_iter().any(|(nx, ny)| map.at(nx, ny) != label && (centre_of((nx, ny)) - centre).length() > here)
}

/// Fits each edge between the corners; gives where they meet.
fn refit(map: &Map, region: &Region, label: Cell, centre: Point, module: f32, guess: [Point; 4]) -> [Option<Point>; 4] {
    let mut lines = [Line::default(); 4];
    for pixel in pixels(map, region, label).filter(|pixel| is_outer(map, *pixel, label, centre)) {
        let point = centre_of(pixel);
        let near_corner = guess.iter().any(|corner| (*corner - point).length() < CORNER_GUARD * module);
        let nearest = (0..4).min_by(|one, two| {
            let distance = |side: usize| to_segment(point, guess[side], guess[(side + 1) % 4]);
            distance(*one).total_cmp(&distance(*two))
        });
        if let (false, Some(side)) = (near_corner, nearest) {
            lines[side].add(point);
        }
    }
    let edges = lines.map(|line| line.edge(centre));
    [0, 1, 2, 3].map(|corner| {
        let fitted = edges[(corner + 3) % 4].zip(edges[corner]).and_then(|(one, two)| meet(one, two));
        fitted.filter(|point| point.is_finite() && (*point - guess[corner]).length() <= MAX_CORNER_SHIFT * module)
    })
}

/// The area inside four corners.
fn area(corners: [Point; 4]) -> f32 {
    let turns = (0..4).map(|at| corners[at].cross(corners[(at + 1) % 4]));
    (turns.sum::<f32>() / 2.0).abs()
}

/// Corners and module size with the threshold's swelling undone.
pub fn unswollen(corners: [Point; 4], centre: Point, stone_area: u32) -> Option<([Point; 4], f32)> {
    let (outer, stone) = (area(corners).sqrt(), (stone_area as f32).sqrt());
    // Swelling widens both alike: sides still differ by four modules.
    let module = (outer - stone) / (FINDER_SIDE - STONE_SIDE);
    let scale = FINDER_SIDE * module / outer;
    let fits = module.is_finite() && module > 0.0 && (MIN_SWELL..=MAX_SWELL).contains(&scale);
    fits.then(|| (corners.map(|corner| centre + (corner - centre) * scale), module))
}

/// The ring's four outer corners, in order round it.
pub fn corners(map: &Map, region: &Region, label: Cell, centre: Point, module: f32) -> [Point; 4] {
    let rough = rough(map, region, label, centre).map(|point| {
        let away = point - centre;
        point + Point::new(0.5 * away.x.signum(), 0.5 * away.y.signum())
    });
    // A second fit sorts edge pixels by the better corners.
    (0..REFITS).fold(rough, |guess, _| {
        let fitted = refit(map, region, label, centre, module, guess);
        [0, 1, 2, 3].map(|corner| fitted[corner].unwrap_or(guess[corner]))
    })
}
