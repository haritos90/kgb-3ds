//! Homebrew releases from the signed table kept on the card.

pub mod check;
pub mod fetch;
pub mod games;
pub mod icons;
pub mod known;
pub mod latest;
pub mod response;
pub mod schedule;
pub mod signed;
pub mod standing;
pub mod update;
pub mod words;

use crate::card::read_kept;
use crate::paths;
use crate::period::NEWS_KEPT;
use crate::platform::Fs;
use crate::storage::RELEASES_FILE;
use crate::store::words::{Shape, named};
use crate::time::{self, DAY_SECONDS};

/// Most bytes of the table, with room to grow.
pub const MAX_TABLE_BYTES: usize = 1 << 18;
/// Kinds of files that are a program each.
const PROGRAMS: &[&str] = &["3dsx", "nds", "dsi", "cia", "firm"];
/// The columns read, wherever the header puts them.
const COLUMNS: [&str; 12] = [
    "name",
    "version",
    "released",
    "ids",
    "files",
    "author",
    "categories",
    "licence",
    "stars",
    "description",
    "app",
    "saves",
];
/// Columns that a table kept before them lacks.
const LATER_COLUMNS: [&str; 6] = ["added", "packed", "launcher", "called", "consoles", "ai"];
/// Joins a cell's items; FAT forbids it in names.
const SEPARATOR: char = '|';
const SHA256_HEX_DIGITS: usize = 64;
/// Hex digits that name an app's details file.
const APP_DIGITS: usize = 32;
/// Hex digits of a launcher file's hash, half of it.
const LAUNCHER_DIGITS: usize = 32;
/// Hex digits of a whole title ID.
const ID_DIGITS_MAX: usize = 16;
/// `YYYY-MM-DD`, its dashes at these places.
const DAY_BYTES: usize = 10;
const DAY_DASHES: [usize; 2] = [4, 7];

/// The longest description kept.
const MOST_DESCRIPTION_BYTES: usize = 1024;

/// Whether the file `path` is a program.
pub fn is_program(path: &str) -> bool {
    paths::has_extension(path, PROGRAMS)
}

/// Whether `text` is a SHA-256 in hex, in either case.
fn is_sha256_hex(text: &str) -> bool {
    text.len() == SHA256_HEX_DIGITS && is_hex(text)
}

fn is_hex(text: &str) -> bool {
    text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// A real day, written `YYYY-MM-DD`.
pub(crate) fn is_day(text: &str) -> bool {
    let is_shaped = |(at, byte): (usize, u8)| {
        if DAY_DASHES.contains(&at) { byte == b'-' } else { byte.is_ascii_digit() }
    };
    text.len() == DAY_BYTES && text.bytes().enumerate().all(is_shaped) && time::parse_day(text).is_some()
}

/// Whether a game keeps progress, as the table judges it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Saves {
    /// Only games are judged.
    #[default]
    Unjudged,
    /// On the SD card.
    Card,
    /// Its settings alone.
    SettingsOnly,
    Nothing,
    /// Judged, without a sure answer.
    Unknown,
}

impl Saves {
    /// A word a newer table adds reads as `Unknown`.
    fn parse(text: &str) -> Saves {
        match text {
            "" => Saves::Unjudged,
            "card" => Saves::Card,
            "settings-only" => Saves::SettingsOnly,
            "none" => Saves::Nothing,
            _ => Saves::Unknown,
        }
    }
}

/// The consoles an app is made for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Consoles {
    #[default]
    Unknown,
    ThreeDs,
    Ds,
    Both,
}

impl Consoles {
    fn parse(cell: &str) -> Consoles {
        let has = |console: &str| split(cell).any(|name| name == console);
        match (has("3DS"), has("DS")) {
            (true, true) => Consoles::Both,
            (true, false) => Consoles::ThreeDs,
            (false, true) => Consoles::Ds,
            (false, false) => Consoles::Unknown,
        }
    }
}

/// How much of an app AI made, by its store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiMade {
    #[default]
    Unknown,
    No,
    Minor,
    Yes,
}

impl AiMade {
    fn parse(cell: &str) -> AiMade {
        match cell {
            "yes" => AiMade::Yes,
            "minor" => AiMade::Minor,
            "no" => AiMade::No,
            _ => AiMade::Unknown,
        }
    }
}

/// One app's row: its newest release and the store's facts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Release {
    pub name: String,
    /// As published, such as `v5.3.0`.
    pub version: String,
    /// `YYYY-MM-DD`; empty when unknown.
    pub released: String,
    /// Unique IDs, or full title IDs above 32 bits.
    pub ids: Vec<u64>,
    /// Card paths; `words` turns their folder words into folders.
    pub files: Vec<String>,
    pub author: String,
    pub categories: Vec<String>,
    pub licence: String,
    /// GitHub stars; none when the store has none.
    pub stars: Option<u32>,
    /// The whole description, on one line.
    pub description: String,
    /// The name of the app's details file, without `.tsv`.
    pub app: String,
    pub saves: Saves,
    /// The day it joined the store, in seconds since 1970.
    pub added: Option<u64>,
    /// The version number its package carries.
    pub packed: Option<u16>,
    /// The start of its launcher file's SHA-256, in hex.
    pub launcher: Box<str>,
    /// The names its packages show on the console.
    pub called: Box<[String]>,
    pub consoles: Consoles,
    pub ai_made: AiMade,
}

/// The table's rows, and how many broke a rule.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Releases {
    pub releases: Vec<Release>,
    pub skipped: usize,
}

/// Where a table's header puts each column.
struct Layout {
    at: [usize; COLUMNS.len()],
    later: [Option<usize>; LATER_COLUMNS.len()],
    width: usize,
}

/// A row's cells: what every table has, then the later.
type Cells<'a> = ([&'a str; COLUMNS.len()], [&'a str; LATER_COLUMNS.len()]);

impl Layout {
    /// None when one of `COLUMNS` is missing: not this table.
    fn of(header: &str) -> Option<Layout> {
        let names: Vec<&str> = header.split('\t').collect();
        let place = |column: &str| names.iter().position(|name| *name == column);
        let mut at = [0; COLUMNS.len()];
        for (own, column) in at.iter_mut().zip(COLUMNS) {
            *own = place(column)?;
        }
        Some(Layout { at, later: LATER_COLUMNS.map(place), width: names.len() })
    }

    /// The cells of a row; none at another width.
    fn cells<'a>(&self, line: &'a str) -> Option<Cells<'a>> {
        let cells: Vec<&str> = line.split('\t').collect();
        let cell = |at: usize| cells.get(at).copied().unwrap_or_default();
        (cells.len() == self.width).then(|| (self.at.map(cell), self.later.map(|at| at.map_or("", cell))))
    }
}

/// Whether KGB 0.38 or older kept `bytes` as its table.
pub fn is_former(bytes: &[u8]) -> bool {
    bytes.starts_with(b"checked\t")
}

/// Whether `text` starts with a table's header.
fn is_table(text: &str) -> bool {
    text.lines().next().and_then(Layout::of).is_some()
}

impl Releases {
    /// The table in `text`; none without its header.
    #[optimize(size)]
    pub fn parse(text: &str) -> Option<Releases> {
        let mut lines = text.lines();
        let layout = Layout::of(lines.next()?)?;
        let mut skipped = 0;
        let releases = lines
            .filter_map(|line| {
                let release = layout.cells(line).and_then(Release::parse);
                skipped += usize::from(release.is_none());
                release
            })
            .collect();
        Some(Releases { releases: fitted(releases), skipped })
    }

    /// The table kept on the card; empty before any check.
    pub fn kept(fs: &dyn Fs) -> Releases {
        let bytes = read_kept(fs, RELEASES_FILE, MAX_TABLE_BYTES as u64).unwrap_or_default();
        Releases::parse(&String::from_utf8_lossy(&bytes)).unwrap_or_default()
    }
}

impl Release {
    /// A row; none when a cell breaks its rule.
    #[optimize(size)]
    fn parse((cells, [added, packed, launcher, called, consoles, ai]): Cells) -> Option<Release> {
        let [
            name,
            version,
            released,
            ids_cell,
            files_cell,
            author,
            categories,
            licence,
            stars,
            description,
            app,
            saves,
        ] = cells;
        let name = named(name);
        let is_sound = !name.is_empty()
            && (released.is_empty() || is_day(released))
            && stars.bytes().all(|byte| byte.is_ascii_digit())
            && app.len() == APP_DIGITS
            && is_hex(app);
        if !is_sound {
            return None;
        }
        let text = String::from;
        let mut ids = Vec::new();
        for part in split(ids_cell) {
            ids.push(parse_id(part)?);
        }
        ids.extend(known::title_of(&name).filter(|title| !ids.contains(title)));
        let mut files = Vec::new();
        for file in split(files_cell) {
            if !words::is_path(file) {
                return None;
            }
            files.push(text(file));
        }
        Some(Release {
            name,
            version: named(version),
            released: text(released),
            ids: fitted(ids),
            files: fitted(files),
            author: named(author),
            categories: texts(categories),
            licence: named(licence),
            stars: if stars.is_empty() { None } else { Some(stars.parse().ok()?) },
            description: Shape::Line.cut(description, MOST_DESCRIPTION_BYTES),
            app: text(app),
            saves: Saves::parse(saves),
            added: Some(added).filter(|day| is_day(day)).and_then(time::parse_day),
            packed: packed.parse().ok().filter(|number| *number != 0),
            launcher: Some(launcher)
                .filter(|hash| hash.len() == LAUNCHER_DIGITS && is_hex(hash))
                .map_or_default(Box::from),
            called: texts(called).into(),
            consoles: Consoles::parse(consoles),
            ai_made: AiMade::parse(ai),
        })
    }

    /// Whether it joined the store lately, seen at `now`.
    pub fn is_new(&self, now: u64) -> bool {
        // Its day may begin before the console's.
        let is_past = |added: &u64| *added <= now.saturating_add(DAY_SECONDS);
        self.added.filter(is_past).is_some_and(|added| now.saturating_sub(added) < NEWS_KEPT.as_secs())
    }

    /// Names of its files in the homebrew folder.
    pub fn homebrew_names(&self) -> impl Iterator<Item = &str> {
        self.files.iter().filter_map(|file| words::homebrew_name(file))
    }

    /// Names of its files, wherever they go.
    pub fn file_names(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|file| paths::name(file)).filter(|name| !name.is_empty())
    }
}

/// An ID as the store lists it, in hex.
fn parse_id(text: &str) -> Option<u64> {
    (is_hex(text) && text.len() <= ID_DIGITS_MAX).then(|| u64::from_str_radix(text, 16).ok()).flatten()
}

/// `items` without spare room, as the table stays in memory.
fn fitted<T>(mut items: Vec<T>) -> Vec<T> {
    items.shrink_to_fit();
    items
}

fn split(cell: &str) -> impl Iterator<Item = &str> {
    cell.split(SEPARATOR).filter(|part| !part.is_empty())
}

/// The items of a cell that show anything.
fn texts(cell: &str) -> Vec<String> {
    fitted(split(cell).map(named).filter(|text| !text.is_empty()).collect())
}

#[cfg(test)]
pub(crate) mod tests;
