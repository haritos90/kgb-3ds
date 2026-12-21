//! Coverage as the faces' four-bit ink; the build shares it.

/// Alpha levels beyond zero that four bits hold.
const NIBBLE_MAX: u32 = 15;
const ALPHA_MAX: u32 = 255;

/// Thickens strokes for the small LCDs.
fn gamma(alpha: u8) -> u8 {
    (255.0 * (f32::from(alpha) / 255.0).powf(0.8)).round() as u8
}

/// An 8-bit coverage as the four-bit level a face keeps.
pub fn level(alpha: u8) -> u8 {
    ((u32::from(gamma(alpha)) * NIBBLE_MAX + ALPHA_MAX / 2) / ALPHA_MAX) as u8
}
