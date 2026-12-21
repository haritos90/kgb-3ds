//! Codes drawn as a camera would see them.

#![expect(dead_code, reason = "each test file uses part of it")]

pub mod effects;
pub mod grid;

use qrcodegen::{Mask, QrCode, QrCodeEcc, QrSegment, Version};
use ui::qr::Level;

/// Rounds and sizes come from these, for larger runs.
pub fn setting(name: &str, default: usize) -> usize {
    std::env::var(name).ok().and_then(|value| value.parse().ok()).unwrap_or(default)
}

/// A small fixed-seed generator.
#[derive(Clone)]
pub struct Seeded(pub u64);

impl Seeded {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ (mixed >> 31)
    }

    pub fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound.max(1) as u64) as usize
    }

    /// Uniform in `0.0..1.0`.
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Roughly normal, mean 0, deviation 1.
    pub fn normal(&mut self) -> f64 {
        (0..12).map(|_| self.unit()).sum::<f64>() - 6.0
    }
}

pub const LEVELS: [Level; 4] = [Level::Low, Level::Medium, Level::Quartile, Level::High];

pub fn ecc(level: Level) -> QrCodeEcc {
    match level {
        Level::Low => QrCodeEcc::Low,
        Level::Medium => QrCodeEcc::Medium,
        Level::Quartile => QrCodeEcc::Quartile,
        Level::High => QrCodeEcc::High,
    }
}

/// A code of exactly `version`, with `mask` or the encoder's.
pub fn make(text: &str, version: u8, level: Level, mask: Option<u8>) -> Option<QrCode> {
    let segments = QrSegment::make_segments(text);
    let version = Version::new(version);
    QrCode::encode_segments_advanced(&segments, ecc(level), version, version, mask.map(Mask::new), false).ok()
}

/// The smallest version that holds `text`.
pub fn smallest(text: &str, level: Level) -> Option<QrCode> {
    QrCode::encode_segments_advanced(
        &QrSegment::make_segments(text),
        ecc(level),
        Version::MIN,
        Version::MAX,
        None,
        false,
    )
    .ok()
}

/// A text of `length` that fills codes as links do.
pub fn link(length: usize, seed: u64) -> String {
    let mut seeded = Seeded(seed);
    let rest = b"abcdefghijklmnopqrstuvwxyz0123456789-_/.";
    let mut text: String = "https://example.com/".chars().take(length).collect();
    text.extend((text.len()..length).map(|_| char::from(rest[seeded.below(rest.len())])));
    text
}

/// A 3x3 projective map, row by row.
#[derive(Clone, Copy, Debug)]
pub struct Projective(pub [[f64; 3]; 3]);

impl Projective {
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        let [first, second, third] = self.0;
        let depth = third[0] * x + third[1] * y + third[2];
        ((first[0] * x + first[1] * y + first[2]) / depth, (second[0] * x + second[1] * y + second[2]) / depth)
    }

    pub fn then(&self, after: &Projective) -> Projective {
        let mut out = [[0.0; 3]; 3];
        for (row, cells) in out.iter_mut().enumerate() {
            for (column, cell) in cells.iter_mut().enumerate() {
                *cell = (0..3).map(|at| after.0[row][at] * self.0[at][column]).sum();
            }
        }
        Projective(out)
    }

    pub fn inverse(&self) -> Projective {
        let matrix = self.0;
        let cofactor = |row: usize, column: usize| {
            let (r1, r2) = ((row + 1) % 3, (row + 2) % 3);
            let (c1, c2) = ((column + 1) % 3, (column + 2) % 3);
            matrix[r1][c1] * matrix[r2][c2] - matrix[r1][c2] * matrix[r2][c1]
        };
        let determinant: f64 = (0..3).map(|column| matrix[0][column] * cofactor(0, column)).sum();
        let mut out = [[0.0; 3]; 3];
        for (row, cells) in out.iter_mut().enumerate() {
            for (column, cell) in cells.iter_mut().enumerate() {
                *cell = cofactor(column, row) / determinant;
            }
        }
        Projective(out)
    }
}

/// Where and how a code sits before the camera.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub width: usize,
    pub height: usize,
    /// The code's centre, as a share of the picture.
    pub centre: (f64, f64),
    /// Picture pixels per module, before tilt.
    pub module: f64,
    /// Turn in the picture's plane, in degrees.
    pub turn: f64,
    /// Tilt away about the vertical and horizontal axes, in degrees.
    pub yaw: f64,
    pub pitch: f64,
    /// Lens barrel, as a share of the half-diagonal.
    pub barrel: f64,
    pub mirrored: bool,
    /// Light modules around the code, in modules.
    pub quiet: f64,
    pub dark: f64,
    pub light: f64,
    pub background: f64,
    /// Subsamples per pixel along each axis.
    pub samples: usize,
}

impl View {
    /// A view whose code fills `share` of the picture's height.
    pub fn new(width: usize, height: usize, modules: usize, share: f64) -> View {
        View {
            width,
            height,
            centre: (0.5, 0.5),
            module: height as f64 * share / modules as f64,
            turn: 0.0,
            yaw: 0.0,
            pitch: 0.0,
            barrel: 0.0,
            mirrored: false,
            quiet: 4.0,
            dark: 30.0,
            light: 220.0,
            background: 128.0,
            samples: 3,
        }
    }

    /// Exactly `scale` pixels a module, square, quiet zone included.
    pub fn exact(side: usize, scale: usize, quiet: usize) -> View {
        let width = (side + 2 * quiet) * scale;
        View {
            module: scale as f64,
            quiet: quiet as f64,
            samples: 1,
            dark: 0.0,
            light: 255.0,
            background: 255.0,
            ..View::new(width, width, side + 2 * quiet, 1.0)
        }
    }

    /// Module space to the picture, through a pinhole camera.
    pub fn projection(&self, side: usize) -> Projective {
        let half = side as f64 / 2.0;
        let flip = if self.mirrored { -1.0 } else { 1.0 };
        let centred = Projective([[flip, 0.0, -half * flip], [0.0, 1.0, -half], [0.0, 0.0, 1.0]]);
        let (turn, yaw, pitch) = (self.turn.to_radians(), self.yaw.to_radians(), self.pitch.to_radians());
        let spin = Projective([[turn.cos(), -turn.sin(), 0.0], [turn.sin(), turn.cos(), 0.0], [0.0, 0.0, 1.0]]);
        // The camera stands four code widths away.
        let distance = 4.0 * side as f64;
        let tilt = Projective([
            [yaw.cos(), 0.0, 0.0],
            [pitch.sin() * yaw.sin(), pitch.cos(), 0.0],
            [-pitch.cos() * yaw.sin() / distance, pitch.sin() / distance, 1.0],
        ]);
        let (x, y) = (self.centre.0 * self.width as f64, self.centre.1 * self.height as f64);
        let place = Projective([[self.module, 0.0, x], [0.0, self.module, y], [0.0, 0.0, 1.0]]);
        centred.then(&spin).then(&tilt).then(&place)
    }
}

/// A grey picture.
#[derive(Clone)]
pub struct Picture {
    pub pixels: Vec<f64>,
    pub width: usize,
    pub height: usize,
}

impl Picture {
    pub fn bytes(&self) -> Vec<u8> {
        self.pixels.iter().map(|value| value.round().clamp(0.0, 255.0) as u8).collect()
    }
}

/// The view's plain ground.
pub fn ground(view: &View) -> Picture {
    Picture { pixels: vec![view.background; view.width * view.height], width: view.width, height: view.height }
}

/// One code drawn on its view's ground.
pub fn draw(code: &QrCode, view: &View) -> Picture {
    let mut picture = ground(view);
    place(&mut picture, code, view);
    picture
}

/// Draws `code` over what the picture holds.
pub fn place(picture: &mut Picture, code: &QrCode, view: &View) {
    place_modules(picture, code.size() as usize, &|x, y| code.get_module(x, y), view);
}

/// Draws any square of modules over what the picture holds.
pub fn place_modules(picture: &mut Picture, side: usize, is_dark: &dyn Fn(i32, i32) -> bool, view: &View) {
    let back = view.projection(side).inverse();
    let samples = view.samples.max(1);
    let half_diagonal = ((view.width * view.width + view.height * view.height) as f64).sqrt() / 2.0;
    let (middle_x, middle_y) = (view.width as f64 / 2.0, view.height as f64 / 2.0);
    let quiet = view.quiet;
    for y in 0..view.height {
        for x in 0..view.width {
            let mut sum = 0.0;
            let mut covered = 0u32;
            for sub in 0..samples * samples {
                let px = x as f64 + (0.5 + (sub % samples) as f64) / samples as f64;
                let py = y as f64 + (0.5 + (sub / samples) as f64) / samples as f64;
                let (dx, dy) = ((px - middle_x) / half_diagonal, (py - middle_y) / half_diagonal);
                let bend = 1.0 + view.barrel * (dx * dx + dy * dy);
                let (column, row) =
                    back.apply(middle_x + dx * half_diagonal / bend, middle_y + dy * half_diagonal / bend);
                let edge = side as f64;
                if column < -quiet || row < -quiet || column >= edge + quiet || row >= edge + quiet {
                    continue;
                }
                covered += 1;
                let on_code = column >= 0.0 && row >= 0.0 && column < edge && row < edge;
                let dark = on_code && is_dark(column as i32, row as i32);
                sum += if dark { view.dark } else { view.light };
            }
            if covered > 0 {
                let share = f64::from(covered) / (samples * samples) as f64;
                let at = y * view.width + x;
                picture.pixels[at] = picture.pixels[at] * (1.0 - share) + sum / (samples * samples) as f64;
            }
        }
    }
}

/// Finder patterns tiled edge to edge with one module between.
pub fn finder_wall(x: usize, y: usize, module: usize) -> u8 {
    let (column, row) = ((x / module) % 8, (y / module) % 8);
    let ring = column.max(row);
    let inner = column.min(row);
    let dark =
        column < 7 && row < 7 && (ring == 6 || inner == 0 || (2..=4).contains(&column) && (2..=4).contains(&row));
    if dark { 0 } else { 255 }
}
