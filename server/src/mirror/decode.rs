//! Reads an answer back into both screens, refusing damage.

use super::answer::{Header, take};
use super::{MOST_LITERALS, RUN_BIAS, Shape};

/// Why an answer was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Damage {
    /// Its head is short, of another version or unknown.
    Header,
    /// It ends inside a screen.
    Short,
    /// A span lies outside its screen.
    Place,
    /// A span's pixels do not fill it exactly.
    Pixels,
    /// Bytes follow the bottom screen.
    Trailing,
}

/// A screen an answer is read into.
pub struct Target<'a> {
    pub shape: Shape,
    pub pixels: &'a mut [u16],
}

/// Applies `answer` to both screens; nothing changes when refused.
pub fn decode(answer: &[u8], top: Target<'_>, bottom: Target<'_>) -> Result<Header, Damage> {
    let mut checked = answer;
    let header = Header::read(&mut checked).ok_or(Damage::Header)?;
    let screens = [top.shape, bottom.shape];
    if screens.iter().zip([&top.pixels, &bottom.pixels]).any(|(shape, pixels)| pixels.len() != shape.pixels()) {
        return Err(Damage::Place);
    }
    let mut rest = checked;
    for shape in screens {
        screen(&mut rest, shape, &mut |_, _| {})?;
    }
    if !rest.is_empty() {
        return Err(Damage::Trailing);
    }
    let mut rest = checked;
    for target in [top, bottom] {
        let h = target.shape.h;
        screen(&mut rest, target.shape, &mut |at, pixel| target.pixels[at.x * h + at.y] = pixel)?;
    }
    Ok(header)
}

/// A pixel's place: its column, and its row upward.
#[derive(Clone, Copy)]
struct At {
    x: usize,
    y: usize,
}

/// Reads one screen's spans, handing each pixel to `put`.
fn screen(bytes: &mut &[u8], shape: Shape, put: &mut dyn FnMut(At, u16)) -> Result<(), Damage> {
    let spans = u32::from_le_bytes(take(bytes).ok_or(Damage::Short)?);
    for _ in 0..spans {
        let [low, high, start, less] = take(bytes).ok_or(Damage::Short)?;
        let (x, start, length) =
            (usize::from(u16::from_le_bytes([low, high])), usize::from(start), 1 + usize::from(less));
        if x >= shape.w || start + length > shape.h {
            return Err(Damage::Place);
        }
        let mut filled = 0;
        while filled < length {
            let [control] = take(bytes).ok_or(Damage::Short)?;
            let control = usize::from(control);
            let (count, is_run) =
                if control < MOST_LITERALS { (control + 1, false) } else { (control - RUN_BIAS, true) };
            if filled + count > length {
                return Err(Damage::Pixels);
            }
            let mut pixel = || take(bytes).map(u16::from_le_bytes).ok_or(Damage::Short);
            let repeated = if is_run { Some(pixel()?) } else { None };
            for at in start + filled..start + filled + count {
                put(At { x, y: at }, repeated.map_or_else(&mut pixel, Ok)?);
            }
            filled += count;
        }
    }
    Ok(())
}
