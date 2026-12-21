//! Three finders in order, and the versions their spacing allows.

use super::fill::Map;
use super::finder::Finder;
use super::format::{VERSION_BITS, version_of, word};
use super::geometry::{Homography, Pair, Point};
use super::group::Three;
use super::tables::{MAX_VERSION, MIN_VERSION, side};
use super::threshold::OFF;

/// Modules across a finder pattern.
const FINDER: f32 = 7.0;
const FINDER_MIDDLE: f32 = 3.5;
/// Corners of three finders, then their centres three times over.
pub const FIRST_PAIRS: usize = 12 + 3 * 3;
/// Versions tried for one three, at most.
pub const MAX_GUESSES: usize = 3;
/// Version information only from this estimate up.
const VERSION_INFO_GUESS: u8 = 6;
/// Picture steps per pixel along a timing line.
const TIMING_STEPS_PER_PIXEL: f32 = 2.0;
/// Runs shorter than this share of a module are noise.
const TIMING_NOISE: f32 = 0.3;
/// How far a timing count may stray from the estimate.
const TIMING_TRUST: i32 = 3;
const LONGEST_TIMING_STEPS: usize = 8192;

/// Finders in order: top left, top right, bottom left.
pub struct Frame {
    pub finders: [Finder; 3],
    /// Each finder's map from its own 7 by 7 square.
    pub local: [Homography; 3],
}

/// The unit square's corners for a finder.
const SQUARE: [Point; 4] =
    [Point::new(0.0, 0.0), Point::new(FINDER, 0.0), Point::new(FINDER, FINDER), Point::new(0.0, FINDER)];

/// Reorders a finder's corners to start top left, going clockwise.
fn ordered(finder: &Finder, across: Point, down: Point) -> [Point; 4] {
    let corners = finder.corners;
    let towards = |corner: &Point| (*corner - finder.centre).dot(across + down);
    let first = (0..4).min_by(|one, two| towards(&corners[*one]).total_cmp(&towards(&corners[*two]))).unwrap_or(0);
    let next = corners[(first + 1) % 4] - corners[first];
    let previous = corners[(first + 3) % 4] - corners[first];
    let step = if next.dot(across) >= previous.dot(across) { 1 } else { 3 };
    [0, 1, 2, 3].map(|turn| corners[(first + turn * step) % 4])
}

/// Turns corners onto the centre lines, surer than small edges.
fn aligned(corners: [Point; 4], centre: Point, across: Option<Point>, down: Option<Point>) -> [Point; 4] {
    let middle = |one: usize, two: usize| (corners[one] + corners[two]) * 0.5;
    let (axis_across, axis_down) = (middle(1, 2) - middle(0, 3), middle(2, 3) - middle(0, 1));
    let target_across = across.map_or(axis_across, |direction| direction * axis_across.length());
    let target_down = down.map_or(axis_down, |direction| direction * axis_down.length());
    let determinant = axis_across.cross(axis_down);
    if determinant.abs() < f32::EPSILON {
        return corners;
    }
    corners.map(|corner| {
        let offset = corner - centre;
        let along_across = offset.cross(axis_down) / determinant;
        let along_down = axis_across.cross(offset) / determinant;
        centre + target_across * along_across + target_down * along_down
    })
}

impl Frame {
    pub fn new(finders: &[Finder], three: Three) -> Option<Frame> {
        let finders = [finders[three.corner], finders[three.across], finders[three.down]];
        let across = finders[1].centre - finders[0].centre;
        let down = finders[2].centre - finders[0].centre;
        let (across, down) = (across * (1.0 / across.length()), down * (1.0 / down.length()));
        let directions = [(Some(across), Some(down)), (Some(across), None), (None, Some(down))];
        let mut local = [Homography::default(); 3];
        for ((map, finder), (along, downward)) in local.iter_mut().zip(&finders).zip(directions) {
            let corners = aligned(ordered(finder, across, down), finder.centre, along, downward);
            let pairs = SQUARE.map(|module| Pair { module, picture: Point::default() });
            let pairs: [Pair; 4] = [0, 1, 2, 3].map(|at| Pair { picture: corners[at], ..pairs[at] });
            let fitted = Homography::fit(&pairs)?;
            // The stone's centre is surer than the corners.
            *map = fitted.shifted(finder.centre - fitted.at(Point::new(FINDER_MIDDLE, FINDER_MIDDLE)));
        }
        Some(Frame { finders, local })
    }

    /// Where `module`, in finder `which`'s own square, lands.
    pub fn near(&self, which: usize, module: Point) -> Point {
        self.local[which].at(module)
    }

    /// Each finder's centre, where it sits in module space.
    pub fn centres(&self, version: u8) -> [Pair; 3] {
        let (near, far) = (FINDER_MIDDLE, side(version) as f32 - FINDER_MIDDLE);
        let modules = [Point::new(near, near), Point::new(far, near), Point::new(near, far)];
        [0, 1, 2].map(|which| Pair { module: modules[which], picture: self.finders[which].centre })
    }

    /// The finders' corners and, weighted up, their centres.
    pub fn pairs(&self, version: u8) -> [Pair; FIRST_PAIRS] {
        let far = side(version) as f32 - FINDER;
        let offsets = [Point::default(), Point::new(far, 0.0), Point::new(0.0, far)];
        let mut pairs = [Pair::default(); FIRST_PAIRS];
        for (which, offset) in offsets.iter().enumerate() {
            for (at, corner) in SQUARE.iter().enumerate() {
                pairs[which * 4 + at] = Pair { module: *corner + *offset, picture: self.near(which, *corner) };
            }
        }
        let centres = self.centres(version);
        pairs[12..].iter_mut().enumerate().for_each(|(at, pair)| *pair = centres[at % 3]);
        pairs
    }

    /// Modules between two finders' centres, seen from each end.
    fn span(&self, from: usize, to: usize, along_x: bool) -> f32 {
        let reach = |which: usize, other: usize| {
            let (across, down) = self.local[which].steps(Point::new(FINDER_MIDDLE, FINDER_MIDDLE));
            let gap = self.finders[other].centre - self.finders[which].centre;
            // Solves across * a + down * b = gap.
            let determinant = across.cross(down);
            let along = if along_x { gap.cross(down) } else { across.cross(gap) };
            (along / determinant).abs()
        };
        f32::midpoint(reach(from, to), reach(to, from))
    }

    /// The version the finders' spacing suggests.
    fn estimate(&self) -> u8 {
        let modules = f32::midpoint(self.span(0, 1, true), self.span(0, 2, false)) + FINDER;
        let version = ((modules - 17.0) / 4.0).round();
        version.clamp(f32::from(MIN_VERSION), f32::from(MAX_VERSION)) as u8
    }

    /// Counts the dark runs between two picture points.
    fn timing(&self, map: &Map, from: Point, to: Point) -> Option<u8> {
        let length = (to - from).length();
        let steps = ((length * TIMING_STEPS_PER_PIXEL) as usize).clamp(2, LONGEST_TIMING_STEPS);
        let module = self.finders.iter().map(|finder| finder.module).sum::<f32>() / 3.0;
        let shortest = ((module * TIMING_STEPS_PER_PIXEL * TIMING_NOISE) as usize).max(1);
        let mut runs = 0;
        let (mut dark, mut length_now) = (false, 0);
        for step in 0..=steps {
            let point = from + (to - from) * (step as f32 / steps as f32);
            let here = map.at(point.x.max(0.0) as usize, point.y.max(0.0) as usize) != OFF;
            if here == dark {
                length_now += 1;
                continue;
            }
            if dark && length_now >= shortest {
                runs += 1;
            }
            (dark, length_now) = (here, 1);
        }
        runs += usize::from(dark && length_now >= shortest);
        let version = (runs % 2 == 1).then(|| (runs - 1) / 2)?;
        u8::try_from(version).ok().filter(|version| (MIN_VERSION..=MAX_VERSION).contains(version))
    }

    /// The version from the two version information blocks.
    fn version_info(&self, map: &Map) -> Option<u8> {
        let read = |which: usize, transposed: bool| {
            version_of(word(VERSION_BITS, |bit| {
                let (along, out) = ((bit / 3) as f32 + 0.5, (bit % 3) as f32 - 3.5);
                let module = if transposed { Point::new(along, out) } else { Point::new(out, along) };
                let point = self.near(which, module);
                map.at(point.x.max(0.0) as usize, point.y.max(0.0) as usize) != OFF
            }))
        };
        match (read(1, false), read(2, true)) {
            (Some(one), Some(two)) => Some(if two.1 < one.1 { two.0 } else { one.0 }),
            (one, two) => one.or(two).map(|found| found.0),
        }
    }

    /// Versions to try, likeliest first; gives how many.
    pub fn guesses(&self, map: &Map, out: &mut [u8; MAX_GUESSES]) -> usize {
        let estimate = self.estimate();
        let across = self.timing(map, self.near(0, Point::new(7.5, 6.5)), self.near(1, Point::new(-0.5, 6.5)));
        let down = self.timing(map, self.near(0, Point::new(6.5, 7.5)), self.near(2, Point::new(6.5, -0.5)));
        let trusted = |guess: Option<u8>| {
            guess.filter(|version| (i32::from(*version) - i32::from(estimate)).abs() <= TIMING_TRUST)
        };
        let info = if estimate >= VERSION_INFO_GUESS { self.version_info(map) } else { None };
        let agreed = trusted(across.filter(|_| across == down));
        let nearby = [Some(estimate + 1), estimate.checked_sub(1)];
        let candidates = [info, agreed, Some(estimate), trusted(across), trusted(down)].into_iter().chain(nearby);
        let mut count = 0;
        for version in candidates.flatten() {
            let valid = (MIN_VERSION..=MAX_VERSION).contains(&version);
            if valid && count < MAX_GUESSES && !out[..count].contains(&version) {
                out[count] = version;
                count += 1;
            }
        }
        count
    }
}
