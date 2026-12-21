//! The page PIN's time left: a pie beside its digits.

use std::f32::consts::TAU;

use super::measure::TEXT_GAP;
use crate::canvas::Canvas;
use crate::model::{Home, PinClock};
use crate::text::Text;

/// About a digit's height across.
const PIE_RADIUS: i32 = 7;
/// The room the pie takes right of the digits.
const WIDTH: i32 = 2 * PIE_RADIUS + 1 + TEXT_GAP;
/// From here on the pie warns of a new PIN.
const ENDING_SECONDS: u8 = 5;
/// Samples per pixel side where the pie's edges blend.
const SAMPLES: i32 = 4;

/// Home's clock, while its PIN shows.
pub(super) fn of(h: &Home) -> Option<PinClock> {
    h.clock.filter(|_| h.pin.is_some())
}

/// Where Home's digits end: left of the clock, if any.
pub(super) fn digits_right(h: &Home, right: i32) -> i32 {
    right - of(h).map_or(0, |_| WIDTH)
}

/// Draws `clock` right of digits ending at `right`, on `baseline`.
pub(super) fn draw(canvas: &mut Canvas, clock: PinClock, right: i32, baseline: i32) {
    let colors = canvas.palette;
    let ink = if clock.left <= ENDING_SECONDS { colors.warning } else { colors.accent };
    let share = f32::from(clock.left) / f32::from(clock.period.max(1));
    let digit = Text::Title.face().extent("0").map_or((0, 0), |ink| (ink.top, ink.bottom));
    let middle = baseline + (digit.0 + digit.1 - 1).div_euclid(2);
    pie(canvas, (right + TEXT_GAP + PIE_RADIUS, middle), share, (ink, colors.track));
}

/// A disc: `share` from twelve is `fill`, the rest `rest`.
fn pie(canvas: &mut Canvas, (x, y): (i32, i32), share: f32, (fill, rest): (u32, u32)) {
    let (radius, step) = (PIE_RADIUS as f32 + 0.5, 1.0 / SAMPLES as f32);
    let total = (SAMPLES * SAMPLES) as u32;
    for dy in -PIE_RADIUS - 1..=PIE_RADIUS + 1 {
        for dx in -PIE_RADIUS - 1..=PIE_RADIUS + 1 {
            let (mut inside, mut filled) = (0, 0);
            for sample in 0..SAMPLES * SAMPLES {
                let sx = dx as f32 - 0.5 + step * ((sample % SAMPLES) as f32 + 0.5);
                let sy = dy as f32 - 0.5 + step * ((sample / SAMPLES) as f32 + 0.5);
                if sx.hypot(sy) > radius {
                    continue;
                }
                inside += 1;
                // Clockwise from twelve; the spent part grows the same way.
                let turned = sx.atan2(-sy).rem_euclid(TAU) / TAU;
                filled += u32::from(turned >= 1.0 - share);
            }
            canvas.blend(x + dx, y + dy, rest, inside * 255 / total);
            canvas.blend(x + dx, y + dy, fill, filled * 255 / total);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::DARK;

    const BASELINE: i32 = 30;
    /// Points in the pie, from its middle.
    const THREE: (i32, i32) = (4, 0);
    const NINE: (i32, i32) = (-4, 0);
    const ELEVEN: (i32, i32) = (-1, -4);

    fn packed(ink: u32) -> u16 {
        let mut dot = Canvas::new(1, 1);
        dot.clear(ink);
        dot.pixel(0, 0)
    }

    /// The pixel `(dx, dy)` from the middle, `left` seconds left.
    fn at(left: u8, (dx, dy): (i32, i32)) -> u16 {
        let mut canvas = Canvas::new(40, 40);
        canvas.set_palette(&DARK);
        canvas.clear(DARK.panel);
        draw(&mut canvas, PinClock { left, period: 30 }, 0, BASELINE);
        let digit = Text::Title.face().extent("0").map_or((0, 0), |ink| (ink.top, ink.bottom));
        let middle = BASELINE + (digit.0 + digit.1 - 1).div_euclid(2);
        canvas.pixel(TEXT_GAP + PIE_RADIUS + dx, middle + dy)
    }

    #[test]
    fn the_pie_empties_clockwise_from_twelve_and_warns_in_its_last_seconds() {
        let (accent, track, warning) = (packed(DARK.accent), packed(DARK.track), packed(DARK.warning));
        assert_eq!([at(30, THREE), at(30, NINE)], [accent; 2]);
        assert_eq!([at(15, THREE), at(15, NINE)], [track, accent]);
        assert_eq!([at(6, NINE), at(6, ELEVEN)], [track, accent]);
        assert_eq!([at(5, ELEVEN), at(4, ELEVEN)], [warning; 2]);
    }
}
