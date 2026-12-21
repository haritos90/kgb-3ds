//! What light, lens and sensor do to a picture.

use super::{Picture, Seeded};

/// Gaussian blur of deviation `sigma` pixels, along rows then columns.
pub fn blur(picture: &mut Picture, sigma: f64) {
    if sigma <= 0.0 {
        return;
    }
    let reach = (sigma * 3.0).ceil() as i64;
    let weights: Vec<f64> = (-reach..=reach).map(|at| (-(at * at) as f64 / (2.0 * sigma * sigma)).exp()).collect();
    let total: f64 = weights.iter().sum();
    let (width, height) = (picture.width as i64, picture.height as i64);
    let pass = |pixels: &[f64], step: (i64, i64)| -> Vec<f64> {
        (0..height * width)
            .map(|at| {
                let (x, y) = (at % width, at / width);
                let taps = weights.iter().zip(-reach..=reach).map(|(weight, offset)| {
                    let tx = (x + offset * step.0).clamp(0, width - 1);
                    let ty = (y + offset * step.1).clamp(0, height - 1);
                    weight * pixels[(ty * width + tx) as usize]
                });
                taps.sum::<f64>() / total
            })
            .collect()
    };
    let across = pass(&picture.pixels, (1, 0));
    picture.pixels = pass(&across, (0, 1));
}

/// Sensor noise of deviation `sigma` grey levels.
pub fn noise(picture: &mut Picture, sigma: f64, seed: u64) {
    let mut seeded = Seeded(seed);
    picture.pixels.iter_mut().for_each(|pixel| *pixel += sigma * seeded.normal());
}

/// Light falling across at `angle`: from `low` to `high` times.
pub fn slope(picture: &mut Picture, angle: f64, low: f64, high: f64) {
    let (cos, sin) = (angle.to_radians().cos(), angle.to_radians().sin());
    let (width, height) = (picture.width as f64, picture.height as f64);
    let reach = width * cos.abs() + height * sin.abs();
    let columns = picture.width;
    picture.pixels.iter_mut().enumerate().for_each(|(at, pixel)| {
        let (x, y) = ((at % columns) as f64, (at / columns) as f64);
        let along = ((x - width / 2.0) * cos + (y - height / 2.0) * sin) / reach + 0.5;
        *pixel *= low + (high - low) * along.clamp(0.0, 1.0);
    });
}

/// Shadow beyond a line, its edge `soft` pixels wide.
pub fn shadow(picture: &mut Picture, through: (f64, f64), angle: f64, depth: f64, soft: f64) {
    let (cos, sin) = (angle.to_radians().cos(), angle.to_radians().sin());
    let width = picture.width;
    let (cx, cy) = (through.0 * width as f64, through.1 * picture.height as f64);
    picture.pixels.iter_mut().enumerate().for_each(|(at, pixel)| {
        let (x, y) = ((at % width) as f64, (at / width) as f64);
        let side = ((x - cx) * sin - (y - cy) * cos) / soft.max(0.5);
        let shade = 1.0 / (1.0 + (-side).exp());
        *pixel *= 1.0 - depth * shade;
    });
}

/// A spot `strength` levels bright, `radius` pixels wide, at `at`.
pub fn glare(picture: &mut Picture, at: (f64, f64), radius: f64, strength: f64) {
    let width = picture.width;
    let (cx, cy) = (at.0 * width as f64, at.1 * picture.height as f64);
    picture.pixels.iter_mut().enumerate().for_each(|(index, pixel)| {
        let (x, y) = ((index % width) as f64, (index / width) as f64);
        let distance = ((x - cx).powi(2) + (y - cy).powi(2)) / (radius * radius);
        *pixel = (*pixel + strength * (-distance).exp()).min(255.0);
    });
}

/// Squeezes the grey range to `low..high`.
pub fn contrast(picture: &mut Picture, low: f64, high: f64) {
    picture.pixels.iter_mut().for_each(|pixel| *pixel = low + (high - low) * (*pixel / 255.0));
}

/// A round blot of grey `value`, `radius` pixels.
pub fn cover(picture: &mut Picture, at: (f64, f64), radius: f64, value: f64) {
    let width = picture.width;
    let (cx, cy) = (at.0 * width as f64, at.1 * picture.height as f64);
    picture.pixels.iter_mut().enumerate().for_each(|(index, pixel)| {
        let (x, y) = ((index % width) as f64, (index / width) as f64);
        if (x - cx).powi(2) + (y - cy).powi(2) <= radius * radius {
            *pixel = value;
        }
    });
}

/// Light on dark: every grey level turned over.
pub fn invert(picture: &mut Picture) {
    picture.pixels.iter_mut().for_each(|pixel| *pixel = 255.0 - *pixel);
}

/// A busy ground of blobs, like a desk or wall.
pub fn clutter(picture: &mut Picture, seed: u64, count: usize) {
    let mut seeded = Seeded(seed);
    let (width, height) = (picture.width, picture.height);
    for _ in 0..count {
        let (x, y) = (seeded.below(width), seeded.below(height));
        let (w, h) = (2 + seeded.below(width / 8 + 2), 2 + seeded.below(height / 8 + 2));
        let value = 40.0 + 180.0 * seeded.unit();
        for row in y..(y + h).min(height) {
            for column in x..(x + w).min(width) {
                picture.pixels[row * width + column] = value;
            }
        }
    }
}
