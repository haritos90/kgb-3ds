//! Finder patterns: a dark ring around a dark stone.

use super::fill::{Filler, Map, Region};
use super::geometry::Point;
use super::outline::{corners, unswollen};
use super::threshold::{Cell, OFF, ON};

pub const MAX_FINDERS: usize = 32;
const FIRST_LABEL: Cell = 2;
/// Regions labelled per pass, at most.
pub const MAX_REGIONS: usize = 2048;
/// Modules across a finder, and across its ring's runs.
const FINDER_MODULES: f32 = 7.0;
const STONE_MODULES: f32 = 3.0;
/// Ring and stone modules together: 24 and 9.
const FINDER_AREA_MODULES: f32 = 33.0;
/// Modules a thin run, and the stone run, may stray.
const THIN_SLACK: f32 = 0.6;
const STONE_SLACK: f32 = 1.3;
/// The column check allows more, for tilt and blur.
const COLUMN_SLACK: f32 = 1.4;
/// Ring area over stone area; 24 / 9 when sharp.
const MIN_AREA_RATIO: f32 = 1.2;
const MAX_AREA_RATIO: f32 = 6.0;
/// How far apart the two centres may sit, in stones.
const MAX_CENTRE_DRIFT: f32 = 0.3;
/// The column's span against the row's.
const MIN_SPAN_RATIO: f32 = 0.5;
const MAX_SPAN_RATIO: f32 = 2.0;
/// Rows between asks whether to go on.
const ROWS_PER_ASK: usize = 32;

/// A finder pattern's centre, ring corners and module size.
#[derive(Clone, Copy, Debug, Default)]
pub struct Finder {
    pub centre: Point,
    /// The ring's outer corners, in order round the ring.
    pub corners: [Point; 4],
    pub module: f32,
}

pub struct Finders {
    regions: Vec<Region>,
    pub found: Vec<Finder>,
    filler: Filler,
}

/// Every label is in use.
struct Full;

/// Why a search ended early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    Asked,
}

/// Whether five runs read thin, thin, stone, thin, thin.
fn is_pattern(runs: [usize; 5], slack: f32) -> bool {
    let total: usize = runs.iter().sum();
    let module = total as f32 / FINDER_MODULES;
    let expected = [1.0, 1.0, STONE_MODULES, 1.0, 1.0];
    let slacks = [THIN_SLACK, THIN_SLACK, STONE_SLACK, THIN_SLACK, THIN_SLACK];
    total >= FINDER_MODULES as usize
        && runs
            .iter()
            .zip(expected)
            .zip(slacks)
            .all(|((run, want), allowed)| (*run as f32 - want * module).abs() <= allowed * slack * module)
}

/// Counts cells from `start` while `keep` holds, at most `most`.
fn run(map: &Map, start: (usize, usize), up: bool, most: usize, keep: impl Fn(Cell) -> bool) -> usize {
    let (x, y) = start;
    let steps = (0..most).take_while(|step| {
        let row = if up { y.checked_sub(*step) } else { Some(y + step) };
        row.is_some_and(|row| row < map.height && keep(map.at(x, row)))
    });
    steps.count()
}

/// Checks the column through `x`, `y`; gives the stone's middle.
fn column_check(map: &Map, x: usize, y: usize, total: usize) -> Option<f32> {
    let most = total * 2;
    let on = |cell: Cell| cell != OFF;
    let off = |cell: Cell| cell == OFF;
    let stone_up = run(map, (x, y), true, most, on);
    let stone_down = run(map, (x, y), false, most, on);
    let top = y.checked_sub(stone_up)?;
    let gap_up = run(map, (x, top), true, most, off);
    let ring_up = run(map, (x, top.checked_sub(gap_up)?), true, most, on);
    let bottom = y + stone_down;
    let gap_down = run(map, (x, bottom), false, most, off);
    let ring_down = run(map, (x, bottom + gap_down), false, most, on);
    let runs = [ring_up, gap_up, stone_up + stone_down - 1, gap_down, ring_down];
    let span: usize = runs.iter().sum();
    let ratio = span as f32 / total as f32;
    let fits = (MIN_SPAN_RATIO..=MAX_SPAN_RATIO).contains(&ratio) && is_pattern(runs, COLUMN_SLACK);
    fits.then(|| (top + 1 + bottom - 1) as f32 / 2.0)
}

/// Whether a ring and a stone make a finder pattern.
fn is_finder(ring: &Region, stone: &Region) -> bool {
    let ratio = ring.area as f32 / stone.area.max(1) as f32;
    let inside =
        ring.left < stone.left && ring.right > stone.right && ring.top < stone.top && ring.bottom > stone.bottom;
    let drift = (ring.centre() - stone.centre()).length();
    let stone_side = f32::from(stone.width().max(stone.height()));
    ring.whole
        && stone.whole
        && !ring.taken
        && !stone.taken
        && inside
        && (MIN_AREA_RATIO..=MAX_AREA_RATIO).contains(&ratio)
        && drift <= MAX_CENTRE_DRIFT * stone_side + 1.0
}

impl Finders {
    pub fn new() -> Finders {
        Finders {
            regions: Vec::with_capacity(MAX_REGIONS),
            found: Vec::with_capacity(MAX_FINDERS),
            filler: Filler::new(),
        }
    }

    pub fn bytes(&self) -> usize {
        self.regions.capacity() * size_of::<Region>()
            + self.found.capacity() * size_of::<Finder>()
            + self.filler.bytes()
    }

    /// Finds finder patterns row by row, relabelling `map`.
    pub fn search(&mut self, map: &mut Map, keep_going: &mut dyn FnMut() -> bool) -> Result<(), Stop> {
        self.regions.clear();
        self.found.clear();
        for y in 0..map.height {
            if y % ROWS_PER_ASK == 0 && !keep_going() {
                return Err(Stop::Asked);
            }
            if !self.scan_row(map, y) {
                break;
            }
        }
        Ok(())
    }

    /// Scans one row; false once labels or room run out.
    fn scan_row(&mut self, map: &mut Map, y: usize) -> bool {
        let mut runs = [0usize; 5];
        let mut seen = 0;
        let mut start = 0;
        let mut dark = map.at(0, y) != OFF;
        for x in 1..=map.width {
            let here = x < map.width && map.at(x, y) != OFF;
            if x < map.width && here == dark {
                continue;
            }
            runs.rotate_left(1);
            runs[4] = x - start;
            seen += 1;
            if dark && seen >= 5 && is_pattern(runs, 1.0) && !self.candidate(map, runs, x, y) {
                return false;
            }
            start = x;
            dark = here;
        }
        true
    }

    /// Tests the runs ending at `end`; false once full.
    fn candidate(&mut self, map: &mut Map, runs: [usize; 5], end: usize, y: usize) -> bool {
        let total: usize = runs.iter().sum();
        let stone_start = end - runs[4] - runs[3] - runs[2];
        let x = stone_start + runs[2] / 2;
        let Some(middle) = column_check(map, x, y, total) else { return true };
        let ring_x = end - total + runs[0] / 2;
        let (Ok(stone), Ok(ring)) = (self.label(map, (x, middle as usize)), self.label(map, (ring_x, y))) else {
            return false;
        };
        let (Some(stone), Some(ring)) = (stone, ring) else { return true };
        let (ring_region, stone_region) = (self.regions[ring], self.regions[stone]);
        if ring == stone || !is_finder(&ring_region, &stone_region) {
            return true;
        }
        self.regions[ring].taken = true;
        self.regions[stone].taken = true;
        let label = FIRST_LABEL + ring as Cell;
        let centre = stone_region.centre();
        let module = ((ring_region.area + stone_region.area) as f32 / FINDER_AREA_MODULES).sqrt();
        let corners = corners(map, &ring_region, label, centre, module);
        let (corners, module) = unswollen(corners, centre, stone_region.area).unwrap_or((corners, module));
        self.found.push(Finder { centre, corners, module });
        self.found.len() < MAX_FINDERS
    }

    /// The region at `at`, filled if new; none if light.
    fn label(&mut self, map: &mut Map, at: (usize, usize)) -> Result<Option<usize>, Full> {
        match map.at(at.0, at.1) {
            OFF => Ok(None),
            ON if self.regions.len() < MAX_REGIONS => {
                let label = FIRST_LABEL + self.regions.len() as Cell;
                let region = self.filler.fill(map, at, ON, label);
                self.regions.push(region);
                Ok(Some(self.regions.len() - 1))
            }
            ON => Err(Full),
            label => Ok(Some(usize::from(label - FIRST_LABEL))),
        }
    }
}
