//! A PIN's time left: a thin bar under its digits.

use super::bar;
use super::parts::Rect;
use crate::canvas::Canvas;
use crate::model::PinClock;

/// From here on the bar warns of a new PIN.
const ENDING_SECONDS: u8 = 5;

/// The time left, as a bar in `ink`.
pub(super) fn draw(canvas: &mut Canvas, clock: PinClock, area: Rect, ink: u32) {
    let ink = if clock.left <= ENDING_SECONDS { canvas.palette.warning } else { ink };
    bar::progress(canvas, area, f32::from(clock.left) / f32::from(clock.period.max(1)), ink);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::DARK;
    use crate::screens::parts::rect;

    const AREA: Rect = rect(4, 6, 60, bar::RULE);

    fn packed(ink: u32) -> u16 {
        let mut dot = Canvas::new(1, 1);
        dot.clear(ink);
        dot.pixel(0, 0)
    }

    /// The bar a third and two thirds along.
    fn at(left: u8) -> [u16; 2] {
        let mut canvas = Canvas::new(70, 12);
        canvas.set_palette(&DARK);
        canvas.clear(DARK.panel);
        draw(&mut canvas, PinClock { left, period: 30 }, AREA, DARK.accent);
        [24, 44].map(|x| canvas.pixel(x, AREA.y))
    }

    #[test]
    fn the_bar_empties_from_its_right_and_warns_in_its_last_seconds() {
        let (accent, track, warning) = (packed(DARK.accent), packed(DARK.track), packed(DARK.warning));
        assert_eq!([at(30), at(15), at(6)], [[accent; 2], [accent, track], [track; 2]]);
        let first = |left: u8| {
            let mut canvas = Canvas::new(70, 12);
            canvas.set_palette(&DARK);
            draw(&mut canvas, PinClock { left, period: 30 }, AREA, DARK.accent);
            canvas.pixel(AREA.x + 3, AREA.y)
        };
        assert_eq!([first(6), first(5), first(3)], [accent, warning, warning]);
    }
}
