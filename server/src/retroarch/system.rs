//! Older systems: their games' endings, folders and cores.

use lang::Label;

use crate::card;
use crate::file_type;
use crate::paths;
use crate::platform::{Fs, Media, Title};
use crate::title_id::{self, GAME};

include!(concat!(env!("OUT_DIR"), "/systems.rs"));

/// Where a title's unique ID sits in its low half.
const UNIQUE_SHIFT: u32 = 8;
/// A Mega Drive image starts with this table of addresses.
const VECTOR_TABLE_BYTES: usize = 0x100;
/// Also Mac disk images' endings: only the folder decides.
const FOLDER_ONLY: [&str; 1] = ["dmg"];
/// How UTF-16 and UTF-8 text may start.
const BYTE_ORDER_MARKS: [&[u8]; 3] = [&[0xFF, 0xFE], &[0xFE, 0xFF], &[0xEF, 0xBB, 0xBF]];

/// A RetroArch core installed as a title of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Core {
    /// Its library's name, as in `fceumm_libretro.cia`.
    pub key: &'static str,
    /// As the HOME Menu shows its title.
    pub name: &'static str,
    /// Compact name that fits a title card's Via cell.
    pub short: &'static str,
    /// Such as `RARCH-FCEUMM`.
    pub product: &'static str,
    pub unique: u32,
    /// The endings its info file names, but discs and sets.
    pub endings: &'static [&'static str],
}

impl Core {
    /// The core named `key` in the table, if listed.
    pub fn by_key(key: &str) -> Option<Core> {
        System::ALL.into_iter().flat_map(System::cores).copied().find(|core| core.key == key)
    }

    /// Its compact name for a title card's Via cell.
    pub fn short_name(self) -> &'static str {
        self.short
    }

    pub fn title_id(self) -> u64 {
        title_id::with_high(u64::from(self.unique) << UNIQUE_SHIFT, GAME)
    }

    /// Whether its info file names `path`'s ending.
    pub fn takes(self, path: &str) -> bool {
        paths::has_extension(paths::name(path), self.endings)
    }

    /// Whether `title` is this core; an unread product code counts.
    pub fn is(self, title: &Title) -> bool {
        title.media != Some(Media::GameCard)
            && title.id == self.title_id()
            && (title.product.is_empty() || title.product == self.product)
    }
}

impl System {
    pub fn key(self) -> &'static str {
        KEYS[self as usize]
    }

    /// Its short form, such as "SNES".
    pub fn form(self) -> Label {
        FORMS[self as usize]
    }

    /// Its name, such as "Super NES".
    pub fn name(self) -> Label {
        NAMES[self as usize]
    }

    /// Where its games lie.
    pub fn folder(self) -> &'static str {
        FOLDERS[self as usize]
    }

    /// The cores that run its games, the preferred first.
    pub fn cores(self) -> &'static [Core] {
        CORES[self as usize]
    }

    /// Its games' endings, without the dot.
    pub fn endings(self) -> &'static [&'static str] {
        ENDINGS[self as usize]
    }

    /// Whether `name`'s ending is one of its games'.
    pub fn holds(self, name: &str) -> bool {
        paths::has_extension(name, self.endings())
    }

    /// `path`'s system; a shared ending counts only in its folder.
    pub fn of(path: &str) -> Option<System> {
        let name = paths::name(path);
        let mut holding = System::ALL.into_iter().filter(|system| system.holds(name));
        let first = holding.next()?;
        if holding.next().is_none() && !is_shared(path) && !paths::has_extension(name, &FOLDER_ONLY) {
            return Some(first);
        }
        System::ALL.into_iter().find(|system| system.holds(name) && paths::is_inside(system.folder(), path))
    }

    /// Its first installed core taking `path`, with its title.
    pub fn installed<'a>(self, titles: &'a [Title], path: &str) -> Option<(Core, &'a Title)> {
        let title = |core: &Core| titles.iter().find(|title| core.is(title)).map(|title| (*core, title));
        self.cores().iter().filter(|core| core.takes(path)).find_map(title)
    }

    /// Whether any of its cores is installed among `titles`.
    pub fn is_served(self, titles: &[Title]) -> bool {
        self.cores().iter().any(|core| titles.iter().any(|title| core.is(title)))
    }

    /// `path`'s ending as its table writes it.
    pub fn ending(self, path: &str) -> Option<&'static str> {
        self.endings().iter().copied().find(|ending| paths::has_extension(paths::name(path), &[ending]))
    }

    /// Its first core that takes `path`, installed or not.
    pub fn taking(self, path: &str) -> Option<Core> {
        self.cores().iter().copied().find(|core| core.takes(path))
    }
}

/// Whether `path`'s ending is another type's too, such as text.
pub fn is_shared(path: &str) -> bool {
    file_type::of(paths::name(path)).is_some()
}

/// Whether the file at `path`, named a game, holds one.
pub fn holds_game(fs: &dyn Fs, path: &str) -> bool {
    is_text(fs, path) == Some(false)
}

/// Whether the file at `path` is text; none if unreadable.
pub fn is_text(fs: &dyn Fs, path: &str) -> Option<bool> {
    if !is_shared(path) {
        return Some(false);
    }
    let mut file = fs.open(path).ok()?;
    let mut head = [0u8; VECTOR_TABLE_BYTES];
    let size = usize::try_from(file.size()).map_or(VECTOR_TABLE_BYTES, |size| size.min(VECTOR_TABLE_BYTES));
    let (is_read, head) = (card::read_exact_at(file.as_mut(), 0, &mut head[..size]).is_ok(), &head[..size]);
    let is_marked = BYTE_ORDER_MARKS.iter().any(|mark| head.starts_with(mark));
    // A vector table holds zero bytes; text, unless UTF-16, none.
    is_read.then(|| is_marked || !head.contains(&0))
}
