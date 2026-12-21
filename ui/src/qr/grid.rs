//! The sampling grid: one map, or one per alignment cell.

use super::fill::Map;
use super::frame::Frame;
use super::geometry::{Homography, Pair, Point};
use super::modules::Modules;
use super::shades::{Shades, is_dark};
use super::tables::{MAX_ALIGNMENTS, MAX_SIDE, alignment_centres, side};
use super::threshold::OFF;

const CELLS: usize = MAX_ALIGNMENTS - 1;
/// Search reach and step in modules: coarse, then fine.
const COARSE_REACH: f32 = 2.0;
const COARSE_STEP: f32 = 0.5;
const FINE_REACH: f32 = 0.5;
const FINE_STEP: f32 = 0.125;
/// Template cells that must match for an alignment pattern.
const MIN_MATCHES: u32 = 22;
const PATTERN_RADIUS: i32 = 2;
/// How often each sure point counts against one finder corner.
const SURE_WEIGHT: usize = 4;
/// Corners, plus three centres and one alignment centre, weighted.
const MAX_PAIRS: usize = 12 + 4 * SURE_WEIGHT;

/// Points on the alignment lattice, and each cell's map.
pub struct Grid {
    side: usize,
    lines: [f32; MAX_ALIGNMENTS],
    count: usize,
    points: [[Point; MAX_ALIGNMENTS]; MAX_ALIGNMENTS],
    found: [[bool; MAX_ALIGNMENTS]; MAX_ALIGNMENTS],
    cells: Box<[[Homography; CELLS]]>,
    cell_of: [u8; MAX_SIDE],
    /// Three rows of module shades, the newest overwriting the oldest.
    shades: Box<[[f32; MAX_SIDE]]>,
}

/// Whether the map is on at a picture point.
fn is_on(map: &Map, point: Point) -> bool {
    point.x >= 0.0 && point.y >= 0.0 && map.at(point.x as usize, point.y as usize) != OFF
}

/// Matching cells of a 5x5 alignment pattern at `centre`.
fn matches(map: &Map, centre: Point, across: Point, down: Point) -> u32 {
    let offsets = (-PATTERN_RADIUS..=PATTERN_RADIUS)
        .flat_map(|row| (-PATTERN_RADIUS..=PATTERN_RADIUS).map(move |column| (column, row)));
    let matching = offsets.filter(|(column, row)| {
        let dark = column.abs().max(row.abs()) != 1;
        is_on(map, centre + across * *column as f32 + down * *row as f32) == dark
    });
    matching.count() as u32
}

/// The best-matching centre within `reach` modules; ties average.
fn search(map: &Map, around: Point, across: Point, down: Point, reach: f32, step: f32) -> (Point, u32) {
    let steps = (reach / step) as i32;
    let offsets = (-steps..=steps).flat_map(|row| (-steps..=steps).map(move |column| (column, row)));
    let place = |(column, row): (i32, i32)| around + across * (column as f32 * step) + down * (row as f32 * step);
    let scored = offsets.map(|offset| (place(offset), matches(map, place(offset), across, down)));
    let (mut best, mut sum, mut count) = (0, Point::default(), 0.0);
    for (point, score) in scored {
        if score > best {
            (best, sum, count) = (score, Point::default(), 0.0);
        }
        if score == best {
            sum = sum + point;
            count += 1.0;
        }
    }
    (if count > 0.0 { sum * (1.0 / count) } else { around }, best)
}

/// The alignment pattern's centre near `predicted`, if one is there.
fn locate(map: &Map, predicted: Point, across: Point, down: Point) -> Option<Point> {
    let (coarse, _) = search(map, predicted, across, down, COARSE_REACH, COARSE_STEP);
    let (fine, score) = search(map, coarse, across, down, FINE_REACH, FINE_STEP);
    (score >= MIN_MATCHES).then_some(fine)
}

/// Pairs with the sure ones repeated, weighting the fit.
fn weighted(loose: &[Pair], sure: &[Pair]) -> ([Pair; MAX_PAIRS], usize) {
    let mut pairs = [Pair::default(); MAX_PAIRS];
    let repeated = sure.iter().flat_map(|pair| std::iter::repeat_n(*pair, SURE_WEIGHT));
    let all = loose.iter().copied().chain(repeated).take(MAX_PAIRS);
    let count = pairs.iter_mut().zip(all).map(|(slot, pair)| *slot = pair).count();
    (pairs, count)
}

impl Grid {
    pub fn new() -> Grid {
        Grid {
            side: 0,
            lines: [0.0; MAX_ALIGNMENTS],
            count: 0,
            points: [[Point::default(); MAX_ALIGNMENTS]; MAX_ALIGNMENTS],
            found: [[false; MAX_ALIGNMENTS]; MAX_ALIGNMENTS],
            cells: vec![[Homography::default(); CELLS]; CELLS].into_boxed_slice(),
            cell_of: [0; MAX_SIDE],
            shades: vec![[0.0; MAX_SIDE]; 3].into_boxed_slice(),
        }
    }

    /// Bytes of heap buffers this grid owns.
    pub fn bytes(&self) -> usize {
        size_of_val(&*self.cells) + size_of_val(&*self.shades)
    }

    /// Builds the grid for `version`; none if the maps fail.
    pub fn build(&mut self, frame: &Frame, version: u8, map: &Map) -> Option<()> {
        let side = side(version);
        let first = Homography::fit(&frame.pairs(version))?;
        let (centres, count) = alignment_centres(version);
        self.side = side;
        self.cell_of = [0; MAX_SIDE];
        if count < 3 {
            self.count = 1;
            let sure = frame.centres(version);
            let corners = &frame.pairs(version)[..12];
            let last = (side - 7) as f32 + 0.5;
            let module = Point::new(last, last);
            let (across, down) = first.steps(module);
            let found = (count > 0).then(|| locate(map, first.at(module), across, down)).flatten();
            let mut all = [Pair::default(); 4];
            all[..3].copy_from_slice(&sure);
            all[3] = Pair { module, picture: found.unwrap_or_default() };
            let (pairs, used) = weighted(corners, &all[..3 + usize::from(found.is_some())]);
            self.cells[0][0] = Homography::fit(&pairs[..used]).unwrap_or(first);
            return Some(());
        }
        self.count = count;
        self.lines.iter_mut().zip(&centres[..count]).for_each(|(line, centre)| *line = *centre as f32 + 0.5);
        self.place_points(&first, map);
        self.place_corners(frame, version, &first);
        self.fit_cells(&first);
        Some(())
    }

    /// Searches for each alignment pattern, in rows from the top.
    fn place_points(&mut self, first: &Homography, map: &Map) {
        let last = self.count - 1;
        for row in 0..self.count {
            for column in 0..self.count {
                let under_finder = (row == 0 && (column == 0 || column == last)) || (column == 0 && row == last);
                let module = Point::new(self.lines[column], self.lines[row]);
                let predicted = first.at(module) + self.drift(first, column, row);
                let (across, down) = first.steps(module);
                let found = if under_finder { None } else { locate(map, predicted, across, down) };
                self.found[row][column] = found.is_some();
                self.points[row][column] = found.unwrap_or(predicted);
            }
        }
    }

    /// Places the lattice points under finders from nearby sure points.
    fn place_corners(&mut self, frame: &Frame, version: u8, first: &Homography) {
        let last = self.count - 1;
        let centres = frame.centres(version);
        let corners = [((0, 0), (1, 1)), ((last, 0), (last - 1, 1)), ((0, last), (1, last - 1))];
        for (which, ((column, row), (inner_column, inner_row))) in corners.into_iter().enumerate() {
            let lattice = [(inner_column, row), (column, inner_row), (inner_column, inner_row)];
            let pairs = lattice.map(|(column, row)| Pair {
                module: Point::new(self.lines[column], self.lines[row]),
                picture: self.points[row][column],
            });
            let pairs = [centres[which], pairs[0], pairs[1], pairs[2]];
            let module = Point::new(self.lines[column], self.lines[row]);
            let local = Homography::fit(&pairs).unwrap_or(*first);
            self.points[row][column] = local.at(module);
        }
    }

    /// Found neighbours' mean offset from the first map.
    fn drift(&self, first: &Homography, column: usize, row: usize) -> Point {
        let neighbours = [(column.checked_sub(1), Some(row)), (Some(column), row.checked_sub(1))];
        let diagonal = [(column.checked_sub(1), row.checked_sub(1)), (Some(column + 1), row.checked_sub(1))];
        let placed = neighbours.into_iter().chain(diagonal).filter_map(|(column, row)| Some((column?, row?)));
        let found = placed.filter(|(column, row)| *column < self.count && self.found[*row][*column]);
        let (sum, count) = found.fold((Point::default(), 0.0), |(sum, count), (column, row)| {
            let module = Point::new(self.lines[column], self.lines[row]);
            (sum + (self.points[row][column] - first.at(module)), count + 1.0)
        });
        if count > 0.0 { sum * (1.0 / count) } else { Point::default() }
    }

    /// Fits each cell's map to its four corners.
    fn fit_cells(&mut self, first: &Homography) {
        let cells = self.count - 1;
        for row in 0..cells {
            for column in 0..cells {
                let corners = [(column, row), (column + 1, row), (column + 1, row + 1), (column, row + 1)];
                let pairs = corners.map(|(column, row)| Pair {
                    module: Point::new(self.lines[column], self.lines[row]),
                    picture: self.points[row][column],
                });
                self.cells[row][column] = Homography::fit(&pairs).unwrap_or(*first);
            }
        }
        for (module, cell) in self.cell_of.iter_mut().enumerate().take(self.side) {
            let inner = self.lines[1..cells].iter().filter(|line| **line <= module as f32 + 0.5).count();
            *cell = inner as u8;
        }
    }

    /// Where the module-space point lands.
    pub fn at(&self, column: f32, row: f32) -> Point {
        let cell = |along: f32| self.cell_of[(along.max(0.0) as usize).min(self.side.saturating_sub(1))];
        self.cells[usize::from(cell(row))][usize::from(cell(column))].at(Point::new(column, row))
    }

    /// Reads every module at its centre into `modules`.
    pub fn sample(&self, map: &Map, modules: &mut Modules) {
        modules.reset(self.side);
        for y in 0..self.side {
            let row = &self.cells[usize::from(self.cell_of[y])];
            for x in 0..self.side {
                let point = row[usize::from(self.cell_of[x])].map(x as f64 + 0.5, y as f64 + 0.5);
                modules.set(x, y, is_on(map, point));
            }
        }
    }

    /// Reads every module from its shade, pushed from its neighbours'.
    pub fn sample_shades(&mut self, shades: &Shades, modules: &mut Modules) {
        let side = self.side;
        modules.reset(side);
        for y in 0..=side {
            if y < side {
                let row = &self.cells[usize::from(self.cell_of[y])];
                for x in 0..side {
                    let point = row[usize::from(self.cell_of[x])].map(x as f64 + 0.5, y as f64 + 0.5);
                    self.shades[y % 3][x] = shades.darkness(point);
                }
            }
            let Some(middle) = y.checked_sub(1) else { continue };
            let rows = [middle + 2, middle, middle + 1].map(|row| &self.shades[row % 3][..side]);
            (0..side).for_each(|x| modules.set(x, middle, is_dark(rows, x, middle == 0, middle + 1 == side)));
        }
    }

    /// The code's outer corners, clockwise from top left.
    pub fn corners(&self) -> [Point; 4] {
        let edge = self.side as f32;
        [self.at(0.0, 0.0), self.at(edge, 0.0), self.at(edge, edge), self.at(0.0, edge)]
    }
}
