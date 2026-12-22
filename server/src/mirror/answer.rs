//! An answer's head: version, flags and numbers, little-endian.

/// The layout this module writes and reads.
pub const VERSION: u8 = 1;
/// Version, flags, slide, watchers, picture number, console-only.
pub const HEADER_BYTES: usize = 9;
/// Draw, compare and encode microseconds, then both screens' bytes.
pub const READOUT_BYTES: usize = 20;
/// A screen's span count before its spans.
pub const SCREEN_HEAD_BYTES: usize = 4;
/// The flag bits.
const KEYFRAME: u8 = 1;
const TOP_WITHHELD: u8 = 2;
const BOTTOM_WITHHELD: u8 = 4;
const DARK: u8 = 8;
const SLOWED: u8 = 16;
const CLOSING: u8 = 32;
const HAS_READOUT: u8 = 64;

/// Screens never sent while they show a secret.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Withheld {
    pub top: bool,
    pub bottom: bool,
}

/// What a picture says besides its pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub withheld: Withheld,
    /// The console's screens are off; the app drew anyway.
    pub is_dark: bool,
    /// The app is closing and stops answering.
    pub is_closing: bool,
}

/// An answer's flags: its newest picture's marks and more.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flags {
    pub marks: Marks,
    /// Every screen not withheld comes whole.
    pub is_keyframe: bool,
    /// A transfer runs, so pictures come less often.
    pub is_slowed: bool,
}

impl Flags {
    fn byte(self) -> u8 {
        let Marks { withheld, is_dark, is_closing } = self.marks;
        let bits = [
            (self.is_keyframe, KEYFRAME),
            (withheld.top, TOP_WITHHELD),
            (withheld.bottom, BOTTOM_WITHHELD),
            (is_dark, DARK),
            (self.is_slowed, SLOWED),
            (is_closing, CLOSING),
        ];
        bits.into_iter().filter(|(is_set, _)| *is_set).fold(0, |byte, (_, bit)| byte | bit)
    }

    fn of(byte: u8) -> Flags {
        let is = |bit: u8| byte & bit != 0;
        let withheld = Withheld { top: is(TOP_WITHHELD), bottom: is(BOTTOM_WITHHELD) };
        let marks = Marks { withheld, is_dark: is(DARK), is_closing: is(CLOSING) };
        Flags { marks, is_keyframe: is(KEYFRAME), is_slowed: is(SLOWED) }
    }
}

/// The tab change the page may replay between pictures.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Slide {
    #[default]
    None,
    Left,
    Right,
}

/// Why presses from the page would be refused now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConsoleOnly {
    #[default]
    None,
    /// A NAND change waits for the keys shown.
    NandKeys,
    /// The system keyboard is open.
    Typing,
    ButtonTest,
    /// The camera's screen is open.
    Scanning,
}

impl ConsoleOnly {
    const ALL: [ConsoleOnly; 5] =
        [ConsoleOnly::None, ConsoleOnly::NandKeys, ConsoleOnly::Typing, ConsoleOnly::ButtonTest, ConsoleOnly::Scanning];

    /// The one written as `byte`, if any.
    pub fn of(byte: u8) -> Option<ConsoleOnly> {
        ConsoleOnly::ALL.get(usize::from(byte)).copied()
    }

    /// Its word in a refusal's detail.
    pub fn word(self) -> &'static str {
        match self {
            ConsoleOnly::None => "none",
            ConsoleOnly::NandKeys => "nand_keys",
            ConsoleOnly::Typing => "typing",
            ConsoleOnly::ButtonTest => "button_test",
            ConsoleOnly::Scanning => "scanning",
        }
    }
}

/// Debug figures of the newest picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Readout {
    pub draw_us: u32,
    pub compare_us: u32,
    pub encode_us: u32,
    pub top_bytes: u32,
    pub bottom_bytes: u32,
}

impl Readout {
    fn fields(self) -> [u32; 5] {
        [self.draw_us, self.compare_us, self.encode_us, self.top_bytes, self.bottom_bytes]
    }
}

/// Everything before the screens' spans.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Header {
    pub flags: Flags,
    pub slide: Slide,
    pub watchers: u8,
    /// The newest picture the answer reaches.
    pub number: u32,
    pub console_only: ConsoleOnly,
    pub readout: Option<Readout>,
}

impl Header {
    /// Its bytes as written.
    pub fn size(&self) -> usize {
        HEADER_BYTES + self.readout.map_or(0, |_| READOUT_BYTES)
    }

    pub fn write(&self, out: &mut Vec<u8>) {
        let readout = if self.readout.is_some() { HAS_READOUT } else { 0 };
        out.extend([VERSION, self.flags.byte() | readout, self.slide as u8, self.watchers]);
        out.extend_from_slice(&self.number.to_le_bytes());
        out.push(self.console_only as u8);
        for field in self.readout.iter().flat_map(|readout| readout.fields()) {
            out.extend_from_slice(&field.to_le_bytes());
        }
    }

    /// Reads a header; none when its bytes are wrong.
    pub(super) fn read(bytes: &mut &[u8]) -> Option<Header> {
        let [version, flags, slide, watchers] = take::<4>(bytes)?;
        let number = u32::from_le_bytes(take(bytes)?);
        let [console_only] = take(bytes)?;
        if version != VERSION {
            return None;
        }
        let slide = [Slide::None, Slide::Left, Slide::Right].get(usize::from(slide)).copied()?;
        let console_only = ConsoleOnly::of(console_only)?;
        let mut field = || take(bytes).map(u32::from_le_bytes);
        let readout = if flags & HAS_READOUT == 0 {
            None
        } else {
            let (draw_us, compare_us, encode_us) = (field()?, field()?, field()?);
            Some(Readout { draw_us, compare_us, encode_us, top_bytes: field()?, bottom_bytes: field()? })
        };
        Some(Header { flags: Flags::of(flags), slide, watchers, number, console_only, readout })
    }
}

/// Appends a screen: its span count, then the spans' bytes.
pub fn write_screen<'a>(out: &mut Vec<u8>, spans: u32, parts: impl IntoIterator<Item = &'a [u8]>) {
    out.extend_from_slice(&spans.to_le_bytes());
    parts.into_iter().for_each(|part| out.extend_from_slice(part));
}

/// The next `N` bytes, taken off the front.
pub(super) fn take<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (head, rest) = bytes.split_first_chunk::<N>()?;
    *bytes = rest;
    Some(*head)
}
