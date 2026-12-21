//! Colours mixed over RGB565 pixels, as 8-bit channels would.

/// Red and blue side by side in one word.
const LANES: u32 = 0x00FF_00FF;
const HALF_LANES: u32 = 0x007F_007F;
const ONE_LANES: u32 = 0x0001_0001;
/// Every share at or past this paints the ink alone.
const OPAQUE: u32 = 255;

pub(crate) fn pack(color: u32) -> u16 {
    let (red, green, blue) = ((color >> 16) & 0xFF, (color >> 8) & 0xFF, color & 0xFF);
    ((red >> 3) << 11 | (green >> 2) << 5 | blue >> 3) as u16
}

pub(crate) fn unpack(pixel: u16) -> (u32, u32, u32) {
    let (red, green, blue) = (u32::from(pixel >> 11) & 31, u32::from(pixel >> 5) & 63, u32::from(pixel) & 31);
    (red << 3 | red >> 2, green << 2 | green >> 4, blue << 3 | blue >> 2)
}

/// Mixes `top` over `under` by `alpha` out of 255.
pub fn mix(under: u32, top: u32, alpha: u32) -> u32 {
    let ch = |shift: u32| {
        let (under_channel, top_channel) = ((under >> shift) & 0xFF, (top >> shift) & 0xFF);
        ((under_channel * (255 - alpha) + top_channel * alpha + 127) / 255) << shift
    };
    ch(16) | ch(8) | ch(0)
}

/// `value / 255` for `value` below 65535, without dividing.
fn by_255(value: u32) -> u32 {
    (value + 1 + (value >> 8)) >> 8
}

/// Both lanes of `value` divided by 255.
fn lanes_by_255(value: u32) -> u32 {
    ((value + ONE_LANES + ((value >> 8) & LANES)) >> 8) & LANES
}

/// An ink split into channels, mixed as `mix` does.
#[derive(Clone, Copy)]
pub(crate) struct Ink {
    /// Red in the low lane, blue in the high one.
    red_blue: u32,
    green: u32,
    packed: u16,
}

impl Ink {
    pub fn new(color: u32) -> Ink {
        let (red, green, blue) = ((color >> 16) & 0xFF, (color >> 8) & 0xFF, color & 0xFF);
        Ink { red_blue: red | blue << 16, green, packed: pack(color) }
    }

    /// This ink over `pixel` by `alpha` out of 255.
    #[inline]
    pub fn over(self, pixel: u16, alpha: u32) -> u16 {
        if alpha >= OPAQUE {
            return self.packed;
        }
        let (red, green, blue) = unpack(pixel);
        let keep = OPAQUE - alpha;
        let red_blue = lanes_by_255((red | blue << 16) * keep + self.red_blue * alpha + HALF_LANES);
        let green = by_255(green * keep + self.green * alpha + 127);
        ((red_blue & 0xF8) << 8 | (green & 0xFC) << 3 | red_blue >> 19) as u16
    }
}

/// An ink at one share, set up for an area.
pub(crate) struct Tint {
    red: [u16; 32],
    green: [u16; 64],
    blue: [u16; 32],
}

impl Tint {
    /// Mixes `ink` by `alpha` over every channel value.
    pub fn new(ink: u32, alpha: u32) -> Tint {
        let ink = Ink::new(ink);
        // A channel's result depends on that channel alone.
        let red = std::array::from_fn(|level| ink.over((level as u16) << 11, alpha) & 0xF800);
        let green = std::array::from_fn(|level| ink.over((level as u16) << 5, alpha) & 0x07E0);
        let blue = std::array::from_fn(|level| ink.over(level as u16, alpha) & 0x001F);
        Tint { red, green, blue }
    }

    #[inline]
    pub fn over(&self, pixel: u16) -> u16 {
        let (red, green, blue) = (usize::from(pixel >> 11), usize::from(pixel >> 5) & 63, usize::from(pixel) & 31);
        self.red[red] | self.green[green] | self.blue[blue]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pixel mixed channel by channel, for comparison.
    fn mixed(pixel: u16, ink: u32, alpha: u32) -> u16 {
        if alpha >= OPAQUE {
            return pack(ink);
        }
        let (red, green, blue) = unpack(pixel);
        pack(mix(red << 16 | green << 8 | blue, ink, alpha))
    }

    /// Every channel value at once: red and blue run apart.
    fn pixel(i: u32) -> u16 {
        ((i % 32) << 11 | i << 5 | ((i * 7) % 32)) as u16
    }

    #[test]
    fn a_split_ink_mixes_exactly_as_before() {
        for shade in 0..=255 {
            let ink = shade << 16 | (shade * 3 % 256) << 8 | (255 - shade);
            let split = Ink::new(ink);
            for alpha in 1..=255 {
                for sample in (0..64).map(pixel) {
                    assert_eq!(split.over(sample, alpha), mixed(sample, ink, alpha), "{sample:04x} {ink:06x} {alpha}");
                }
            }
        }
    }

    #[test]
    fn a_tint_mixes_exactly_as_before() {
        for (ink, alpha) in [(0x000000, 140), (0x7F7F7F, 1), (0xFFFFFF, 254), (0x1E90FF, 92), (0xE8E8E8, 255)] {
            let tint = Tint::new(ink, alpha);
            assert!((0..=u16::MAX).all(|pixel| tint.over(pixel) == mixed(pixel, ink, alpha)), "{ink:06x} {alpha}");
        }
    }

    #[test]
    fn the_shifted_division_holds_for_every_mix() {
        let most = 255 * 255 + 127;
        assert!((0..=most).all(|value| by_255(value) == value / 255));
    }
}
