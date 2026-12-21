//! QR codes read from grey pictures, such as a camera's.

mod codewords;
mod decode;
mod fill;
mod finder;
mod format;
mod frame;
mod geometry;
mod grid;
mod group;
mod modules;
mod outline;
mod reed_solomon;
mod segments;
mod shades;
mod tables;
mod threshold;

#[cfg(test)]
mod tests;

pub use self::decode::MAX_TEXT_BYTES;
use self::decode::{Decoded, Work};
use self::fill::Map;
use self::finder::{Finder, Finders};
use self::frame::{Frame, MAX_GUESSES};
pub use self::geometry::Point;
use self::grid::Grid;
use self::group::{MAX_ATTEMPTS, Three, threes};
use self::modules::Modules;
use self::shades::Shades;
use self::threshold::Levels;
pub use self::threshold::Polarity;

/// The widest or tallest picture any scanner takes.
pub const MAX_PICTURE_SIDE: usize = 4096;

/// A luminance byte per pixel, row by row, top first.
#[derive(Clone, Copy, Debug)]
pub struct Grey<'a> {
    pub pixels: &'a [u8],
    pub width: usize,
    pub height: usize,
}

/// How much of a code may be lost yet read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    /// About 7 %.
    Low = 0,
    /// About 15 %.
    Medium = 1,
    /// About 25 %.
    Quartile = 2,
    /// About 30 %.
    High = 3,
}

/// A code read from a picture.
#[derive(Clone, Copy, Debug)]
pub struct Code<'a> {
    pub text: &'a str,
    pub version: u8,
    pub level: Level,
    /// Outer corners in pixels, clockwise from the code's top left.
    pub corners: [Point; 4],
    /// Read from a mirror image.
    pub mirrored: bool,
    /// Read as light modules on a dark ground.
    pub light_on_dark: bool,
}

/// Why a picture gave no text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoCode {
    /// Larger than the scanner takes, or short of pixels.
    Unfit,
    /// Nothing like a code's three corner marks.
    NotFound,
    /// Corner marks, but no code read from them.
    Unreadable,
    /// A whole code, holding what this scanner does not give.
    Refused(Refusal),
    /// The caller asked to stop.
    Stopped,
}

/// What a code may hold that gives no text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Shift JIS characters, which need a table of thousands.
    Kanji,
    /// GB 2312 characters, the same.
    Hanzi,
    /// One part of a text split over several codes.
    StructuredAppend,
    /// GS1 or industry data, which is not text.
    Fnc1,
    /// A character set other than UTF-8, ASCII or ISO 8859-1.
    Eci(u32),
    /// Bytes that are not UTF-8.
    NotUtf8,
}

/// Why a decode gave no text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    Unreadable,
    Refused(Refusal),
}

/// Reads codes with buffers sized once, for its largest picture.
pub struct Scanner {
    width: usize,
    height: usize,
    map: Vec<threshold::Cell>,
    levels: Levels,
    finders: Finders,
    reading: Reading,
}

/// What one attempt at a code uses.
struct Reading {
    grid: Grid,
    modules: Modules,
    work: Work,
}

/// A read code before its text is borrowed.
struct Found {
    decoded: Decoded,
    version: u8,
    corners: [Point; 4],
    light_on_dark: bool,
}

impl Scanner {
    /// A scanner for pictures up to `width` by `height`.
    pub fn new(width: usize, height: usize) -> Scanner {
        let (width, height) = (width.clamp(1, MAX_PICTURE_SIDE), height.clamp(1, MAX_PICTURE_SIDE));
        Scanner {
            width,
            height,
            map: vec![0; width * height],
            levels: Levels::new(width, height),
            finders: Finders::new(),
            reading: Reading { grid: Grid::new(), modules: Modules::new(), work: Work::new() },
        }
    }

    /// Bytes of working memory it holds, whatever it reads.
    pub fn work_bytes(&self) -> usize {
        size_of::<Scanner>()
            + self.map.len() * size_of::<threshold::Cell>()
            + self.levels.bytes()
            + self.finders.bytes()
            + self.reading.grid.bytes()
            + self.reading.modules.bytes()
            + self.reading.work.bytes()
    }

    /// The text of a code in `picture`.
    pub fn scan(&mut self, picture: Grey<'_>, polarity: Polarity) -> Result<Code<'_>, NoCode> {
        self.scan_while(picture, polarity, &mut || true)
    }

    /// As `scan`, asking `keep_going` between steps; false stops it.
    pub fn scan_while(
        &mut self,
        picture: Grey<'_>,
        polarity: Polarity,
        keep_going: &mut dyn FnMut() -> bool,
    ) -> Result<Code<'_>, NoCode> {
        let (width, height) = (picture.width, picture.height);
        let fits = width <= self.width && height <= self.height && picture.pixels.len() >= width * height;
        if !fits {
            return Err(NoCode::Unfit);
        }
        if width == 0 || height == 0 {
            return Err(NoCode::NotFound);
        }
        self.levels.measure(picture.pixels, width, height);
        let passes: &[bool] = match polarity {
            Polarity::DarkOnLight => &[true],
            Polarity::LightOnDark => &[false],
            Polarity::Either => &[true, false],
        };
        let mut outcome = NoCode::NotFound;
        for dark in passes {
            match self.pass(picture, *dark, keep_going) {
                Ok(found) => return Ok(self.code(&found)),
                Err(NoCode::NotFound) => {}
                Err(NoCode::Unreadable) if matches!(outcome, NoCode::Refused(_)) => {}
                Err(other) if other == NoCode::Stopped => return Err(other),
                Err(other) => outcome = other,
            }
        }
        Err(outcome)
    }

    fn code(&self, found: &Found) -> Code<'_> {
        let text = &self.reading.work.text[..found.decoded.length];
        Code {
            text: std::str::from_utf8(text).unwrap_or_default(),
            version: found.version,
            level: found.decoded.level,
            corners: found.corners,
            mirrored: found.decoded.mirrored,
            light_on_dark: found.light_on_dark,
        }
    }

    /// One polarity: find the corner marks, then try their threes.
    fn pass(&mut self, picture: Grey<'_>, dark: bool, keep_going: &mut dyn FnMut() -> bool) -> Result<Found, NoCode> {
        if !keep_going() {
            return Err(NoCode::Stopped);
        }
        let (width, height) = (picture.width, picture.height);
        self.levels.binarize(picture.pixels, width, height, dark, &mut self.map);
        let mut map = Map { cells: &mut self.map[..width * height], width, height };
        self.finders.search(&mut map, keep_going).map_err(|_| NoCode::Stopped)?;
        let mut tried = [Three::default(); MAX_ATTEMPTS];
        let count = threes(&self.finders.found, width, height, &mut tried);
        if count == 0 {
            return Err(NoCode::NotFound);
        }
        let shades = Shades { pixels: picture.pixels, width, height, levels: &self.levels, dark };
        let mut outcome = NoCode::Unreadable;
        for three in &tried[..count] {
            if !keep_going() {
                return Err(NoCode::Stopped);
            }
            match self.reading.attempt(&self.finders.found, *three, &map, &shades) {
                Ok((decoded, version, corners)) => {
                    return Ok(Found { decoded, version, corners, light_on_dark: !dark });
                }
                Err(Fault::Refused(why)) => outcome = NoCode::Refused(why),
                Err(Fault::Unreadable) => {}
            }
        }
        Err(outcome)
    }
}

impl Reading {
    /// Tries one three at each likely version.
    fn attempt(
        &mut self,
        finders: &[Finder],
        three: Three,
        map: &Map,
        shades: &Shades,
    ) -> Result<(Decoded, u8, [Point; 4]), Fault> {
        let frame = Frame::new(finders, three).ok_or(Fault::Unreadable)?;
        let mut guesses = [0u8; MAX_GUESSES];
        let count = frame.guesses(map, &mut guesses);
        for version in &guesses[..count] {
            if self.grid.build(&frame, *version, map).is_none() {
                continue;
            }
            self.grid.sample(map, &mut self.modules);
            let mut outcome = self.work.decode(&mut self.modules, *version);
            if matches!(outcome, Err(Fault::Unreadable)) {
                self.grid.sample_shades(shades, &mut self.modules);
                outcome = self.work.decode(&mut self.modules, *version);
            }
            match outcome {
                Ok(decoded) => return Ok((decoded, *version, self.grid.corners())),
                Err(Fault::Refused(why)) => return Err(Fault::Refused(why)),
                Err(Fault::Unreadable) => {}
            }
        }
        Err(Fault::Unreadable)
    }
}
