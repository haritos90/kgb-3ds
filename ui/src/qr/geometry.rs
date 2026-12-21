//! Points, and projective maps from module space to pictures.

use std::ops::{Add, Mul, Sub};

/// Unknowns of a homography whose last entry is one.
const UNKNOWNS: usize = 8;
/// Below this a pivot counts as zero.
const SINGULAR: f64 = 1e-12;

/// A place in the picture, in pixels; centres at halves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

impl Point {
    pub const fn new(x: f32, y: f32) -> Point {
        Point { x, y }
    }

    pub fn dot(self, other: Point) -> f32 {
        self.x * other.x + self.y * other.y
    }

    /// The cross product's z part; positive turns clockwise on screen.
    pub fn cross(self, other: Point) -> f32 {
        self.x * other.y - self.y * other.x
    }

    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

impl Add for Point {
    type Output = Point;
    fn add(self, other: Point) -> Point {
        Point::new(self.x + other.x, self.y + other.y)
    }
}

impl Sub for Point {
    type Output = Point;
    fn sub(self, other: Point) -> Point {
        Point::new(self.x - other.x, self.y - other.y)
    }
}

impl Mul<f32> for Point {
    type Output = Point;
    fn mul(self, by: f32) -> Point {
        Point::new(self.x * by, self.y * by)
    }
}

/// A module-space point and where it lies in the picture.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pair {
    pub module: Point,
    pub picture: Point,
}

/// Module space to picture: a 3x3 matrix, last entry one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Homography([f64; UNKNOWNS]);

/// Moves points to the origin and scales to unit spread.
#[derive(Clone, Copy)]
struct Normal {
    x: f64,
    y: f64,
    scale: f64,
}

impl Normal {
    fn of(points: impl Iterator<Item = Point> + Clone) -> Option<Normal> {
        let count = points.clone().count() as f64;
        let x = points.clone().map(|point| f64::from(point.x)).sum::<f64>() / count;
        let y = points.clone().map(|point| f64::from(point.y)).sum::<f64>() / count;
        let spread = points.map(|point| (f64::from(point.x) - x).hypot(f64::from(point.y) - y)).sum::<f64>() / count;
        (spread > SINGULAR && spread.is_finite()).then_some(Normal { x, y, scale: 1.0 / spread })
    }

    fn apply(self, point: Point) -> (f64, f64) {
        ((f64::from(point.x) - self.x) * self.scale, (f64::from(point.y) - self.y) * self.scale)
    }

    /// As a 3x3 matrix, row by row.
    fn matrix(self) -> [[f64; 3]; 3] {
        [[self.scale, 0.0, -self.scale * self.x], [0.0, self.scale, -self.scale * self.y], [0.0, 0.0, 1.0]]
    }

    fn inverse(self) -> [[f64; 3]; 3] {
        [[1.0 / self.scale, 0.0, self.x], [0.0, 1.0 / self.scale, self.y], [0.0, 0.0, 1.0]]
    }
}

fn product(left: [[f64; 3]; 3], right: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    out.iter_mut().enumerate().for_each(|(row, cells)| {
        cells.iter_mut().enumerate().for_each(|(column, cell)| {
            *cell = (0..3).map(|at| left[row][at] * right[at][column]).sum();
        });
    });
    out
}

/// Solves the normal equations by elimination with partial pivoting.
fn solve(mut system: [[f64; UNKNOWNS + 1]; UNKNOWNS]) -> Option<[f64; UNKNOWNS]> {
    for column in 0..UNKNOWNS {
        let pivot =
            (column..UNKNOWNS).max_by(|one, two| system[*one][column].abs().total_cmp(&system[*two][column].abs()))?;
        if system[pivot][column].abs() < SINGULAR {
            return None;
        }
        system.swap(column, pivot);
        let lead = system[column];
        for row in system.iter_mut().skip(column + 1) {
            let factor = row[column] / lead[column];
            row.iter_mut().zip(lead.iter()).skip(column).for_each(|(cell, top)| *cell -= factor * top);
        }
    }
    let mut solution = [0.0; UNKNOWNS];
    for row in (0..UNKNOWNS).rev() {
        let known: f64 = (row + 1..UNKNOWNS).map(|column| system[row][column] * solution[column]).sum();
        solution[row] = (system[row][UNKNOWNS] - known) / system[row][row];
    }
    solution.iter().all(|value| value.is_finite()).then_some(solution)
}

impl Homography {
    /// The least-squares fit to four pairs or more.
    pub fn fit(pairs: &[Pair]) -> Option<Homography> {
        if pairs.len() < 4 {
            return None;
        }
        let from = Normal::of(pairs.iter().map(|pair| pair.module))?;
        let to = Normal::of(pairs.iter().map(|pair| pair.picture))?;
        let mut system = [[0.0; UNKNOWNS + 1]; UNKNOWNS];
        for pair in pairs {
            let (column, row) = from.apply(pair.module);
            let (x, y) = to.apply(pair.picture);
            let rows = [
                [column, row, 1.0, 0.0, 0.0, 0.0, -column * x, -row * x, x],
                [0.0, 0.0, 0.0, column, row, 1.0, -column * y, -row * y, y],
            ];
            for row in rows {
                system.iter_mut().zip(row).for_each(|(sums, left)| {
                    sums.iter_mut().zip(row).for_each(|(sum, right)| *sum += left * right);
                });
            }
        }
        let found = solve(system)?;
        let normal = [[found[0], found[1], found[2]], [found[3], found[4], found[5]], [found[6], found[7], 1.0]];
        let matrix = product(product(to.inverse(), normal), from.matrix());
        let last = matrix[2][2];
        if last.abs() < SINGULAR {
            return None;
        }
        let flat = [matrix[0][0], matrix[0][1], matrix[0][2], matrix[1][0], matrix[1][1], matrix[1][2]];
        let mut entries = [0.0; UNKNOWNS];
        entries.iter_mut().zip(flat.into_iter().chain([matrix[2][0], matrix[2][1]])).for_each(|(entry, value)| {
            *entry = value / last;
        });
        Some(Homography(entries))
    }

    /// Where the module-space point `column`, `row` lands.
    pub fn map(&self, column: f64, row: f64) -> Point {
        let [x_across, x_down, x_shift, y_across, y_down, y_shift, z_across, z_down] = self.0;
        let depth = z_across * column + z_down * row + 1.0;
        let x = (x_across * column + x_down * row + x_shift) / depth;
        let y = (y_across * column + y_down * row + y_shift) / depth;
        Point::new(x as f32, y as f32)
    }

    /// The same map followed by a shift of `by` pixels.
    pub fn shifted(&self, by: Point) -> Homography {
        let [x_across, x_down, x_shift, y_across, y_down, y_shift, z_across, z_down] = self.0;
        let (dx, dy) = (f64::from(by.x), f64::from(by.y));
        Homography([
            x_across + dx * z_across,
            x_down + dx * z_down,
            x_shift + dx,
            y_across + dy * z_across,
            y_down + dy * z_down,
            y_shift + dy,
            z_across,
            z_down,
        ])
    }

    pub fn at(&self, module: Point) -> Point {
        self.map(f64::from(module.x), f64::from(module.y))
    }

    /// One module's step along each axis near `module`.
    pub fn steps(&self, module: Point) -> (Point, Point) {
        let (column, row) = (f64::from(module.x), f64::from(module.y));
        let across = self.map(column + 0.5, row) - self.map(column - 0.5, row);
        let down = self.map(column, row + 0.5) - self.map(column, row - 0.5);
        (across, down)
    }
}
