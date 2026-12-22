//! Forwarders: titles whose HOME Menu icon starts a game file.

use std::cell::OnceCell;
use std::io;
use std::ops::RangeInclusive;
use std::sync::Arc;

use super::installed::nand_content;
use super::kept::Build;
use super::listing::{self, TitleSource};
use crate::card;
use crate::failure::Failure;
use crate::paths;
use crate::platform::{FileRead, Fs, Starts, Title};
use crate::storage::joined::Storages;
use crate::storage::{Change, RomFs};
use crate::title_id::{self, Kind};

/// The file a 3DS forwarder's RomFS names its game in.
const PATH_FILE: &str = "/path.txt";
/// How a read path starts: the DS side's SD card.
const SD_PREFIX: &str = "sd:/";
const BYTE_ORDER_MARK: char = '\u{FEFF}';
/// Far above any card path; longer text is refused.
const PATH_BYTES_MAX: usize = 512;
/// DSiWare templates' path fields: the shipped one, then the built-in.
const PATH_FIELDS: [u64; 2] = [0x1_DD74, 0x2_29BC];
const PATH_FIELD_BYTES: usize = 252;
/// What a template never filled holds in its field.
const UNFILLED: &str = "<<<";
/// The 3DS generator's unique IDs and product codes.
const UNIQUE_IDS: RangeInclusive<u32> = 0xF_F400..=0xF_F7FF;
const UNIQUE_ID_SHIFT: u32 = 8;
const UNIQUE_ID_MASK: u32 = 0xF_FFFF;
const PRODUCT_START: &str = "CTR-H-";
/// Larger 3DS titles are games; read only with a marker.
const PROBE_BYTES_MAX: u64 = 16 << 20;
/// A DSiWare title's content files.
const CONTENT_EXTENSION: &str = "app";

/// Which of a title's own files may name a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    /// A 3DS title's RomFS, for `path.txt`.
    RomFs,
    /// A DSiWare title's DS image, at a template's field.
    DsImage,
}

/// The generator's marks: its unique IDs or product codes.
fn has_marker(id: u64, product: &str) -> bool {
    let unique = title_id::low(id) >> UNIQUE_ID_SHIFT & UNIQUE_ID_MASK;
    UNIQUE_IDS.contains(&unique) || product.starts_with(PRODUCT_START)
}

impl Probe {
    /// What to read of `build`; none for titles never forwarders.
    pub fn of(build: &Build, product: &str) -> Option<Probe> {
        match Kind::of(build.id) {
            Kind::DsiWare => Some(Probe::DsImage),
            Kind::Game if build.size <= PROBE_BYTES_MAX || has_marker(build.id, product) => Some(Probe::RomFs),
            Kind::Game | Kind::Update | Kind::Dlc | Kind::Other => None,
        }
    }
}

/// `rest`, what follows `sd:/`, as a card path.
fn on_card(rest: &str) -> Result<String, Failure> {
    if rest.len() > PATH_BYTES_MAX {
        return Err(Failure::PathTooLong);
    }
    paths::normalize(rest).filter(|path| path != "/").ok_or(Failure::InvalidPath)
}

/// A `path.txt`'s first line, such as `sd:/roms/nds/Game.nds`.
pub fn from_line(bytes: &[u8]) -> Result<String, Failure> {
    let text = str::from_utf8(bytes).map_err(|_| Failure::InvalidData)?;
    let line = text.trim_start_matches(BYTE_ORDER_MARK).lines().next().unwrap_or_default();
    on_card(line.strip_prefix(SD_PREFIX).ok_or(Failure::NotOnCard)?)
}

/// The game a 3DS forwarder's `path.txt` names; none without one.
pub fn from_romfs(file: Box<dyn FileRead>) -> Result<Option<String>, Failure> {
    match card::read_capped(&RomFs::new(file), PATH_FILE, PATH_BYTES_MAX as u64) {
        Ok(bytes) => from_line(&bytes).map(Some),
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => Err(Failure::PathTooLong),
        Err(_) => Ok(None),
    }
}

/// A filled field: the path after `sd:/`, NUL padded.
fn from_field(field: &[u8]) -> Result<Option<String>, Failure> {
    let end = field.iter().position(|byte| *byte == 0).ok_or(Failure::PathTooLong)?;
    let text = str::from_utf8(&field[..end]).map_err(|_| Failure::InvalidData)?;
    if text.is_empty() || text.starts_with(UNFILLED) {
        return Ok(None);
    }
    on_card(text).map(Some)
}

/// The game a DSiWare forwarder's image names; none without one.
pub fn from_ds_image(file: &mut dyn FileRead) -> Result<Option<String>, Failure> {
    let prefix = SD_PREFIX.as_bytes();
    for at in PATH_FIELDS {
        let mut bytes = [0u8; SD_PREFIX.len() + PATH_FIELD_BYTES];
        if card::read_exact_at(file, at - prefix.len() as u64, &mut bytes).is_err() {
            continue;
        }
        if let Some(field) = bytes.strip_prefix(prefix)
            && let Some(path) = from_field(field)?
        {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// A DSiWare title's DS image on the TWL NAND.
fn ds_image(nand: &dyn Fs, id: u64) -> io::Result<Box<dyn FileRead>> {
    let folder = nand_content(id);
    let is_content = |name: &String| paths::has_extension(name, &[CONTENT_EXTENSION]);
    let names = card::listed(nand, &folder).into_iter().filter(|entry| !entry.is_folder).map(|entry| entry.name);
    let name = names.filter(is_content).min().ok_or_else(|| Failure::NotFound.io(io::ErrorKind::NotFound))?;
    nand.open(&paths::join(&folder, &name))
}

/// The TWL NAND, read-only, opened at a run's first DSiWare.
#[derive(Default)]
pub struct Nand(OnceCell<Option<Arc<dyn Fs>>>);

impl Nand {
    fn get(&self, source: &dyn TitleSource) -> Option<&dyn Fs> {
        // The joined storages refuse every NAND write.
        let open = || source.twl_nand().ok().map(|twl| Arc::new(Storages::new(twl.clone()).with_nand(None, Some(twl))));
        self.0.get_or_init(|| open().map(|nand| nand as Arc<dyn Fs>)).as_deref()
    }
}

/// The game `build` starts; an error says why not.
pub fn read(source: &dyn TitleSource, nand: &Nand, build: &Build, probe: Probe) -> Result<Option<String>, Failure> {
    match probe {
        Probe::RomFs => source.romfs(build).map_or(Ok(None), from_romfs),
        Probe::DsImage => {
            let image = nand.get(source).map(|nand| ds_image(nand, build.id));
            image.and_then(Result::ok).map_or(Ok(None), |mut file| from_ds_image(file.as_mut()))
        }
    }
}

/// A forwarder's game, before the card is looked at.
pub fn starts(path: String) -> Arc<Starts> {
    Arc::new(Starts { path, is_there: None, code: String::new() })
}

/// Whether `game` is `path` or inside it, in any case.
pub fn holds(path: &str, game: &str) -> bool {
    paths::is_same(game, path) || paths::is_inside(path, game)
}

/// Whether `title`'s game is `path` or lies in it.
fn has_game_in(title: &Title, path: &str) -> bool {
    title.starts.as_ref().is_some_and(|starts| holds(path, &starts.path))
}

/// Forwarder titles whose game is in one of `paths`.
pub fn starters<'a>(titles: &'a [Title], paths: &'a [String]) -> impl Iterator<Item = &'a Title> {
    titles.iter().filter(|title| paths.iter().any(|path| has_game_in(title, path)))
}

/// How many start a game in `paths`; none until read.
pub fn icons(titles: &[Title], paths: &[String]) -> Option<usize> {
    (!titles.iter().any(listing::is_waiting)).then(|| starters(titles, paths).count())
}

/// The forwarder titles `change` leaves without their game.
pub fn broken_by(titles: &[Title], change: &Change) -> usize {
    let moved: Vec<String> = match change {
        Change::Delete { paths, .. } => paths.clone(),
        // The card finds a name in any case.
        Change::Rename { from, to } if !paths::is_same(from, to) => vec![from.clone()],
        Change::Move { sources, target, .. } => {
            let stays = |source: &&String| paths::is_same(&paths::join(target, paths::name(source)), source);
            sources.iter().filter(|source| !stays(source)).cloned().collect()
        }
        Change::Rename { .. }
        | Change::Copy { .. }
        | Change::NewFolder { .. }
        | Change::NewFile { .. }
        | Change::SaveEdit { .. }
        | Change::Extract { .. }
        | Change::Install { .. } => Vec::new(),
    };
    starters(titles, &moved).count()
}

#[cfg(test)]
mod tests;
