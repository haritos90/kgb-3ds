//! Forwarders: titles whose HOME Menu icon starts a game file.

use std::cell::OnceCell;
use std::io;
use std::ops::RangeInclusive;
use std::sync::Arc;

use super::installed::nand_content;
use super::kept::Build;
use super::listing::{self, TitleSource};
use super::title_type;
use crate::card;
use crate::failure::Failure;
use crate::games::Facts;
use crate::paths;
use crate::platform::{CoreInfo, CoreMode, FileRead, Fs, Probed, Runner, Starts, Title};
use crate::retroarch::System;
use crate::roms::RomKind;
use crate::storage::joined::Storages;
use crate::storage::{Change, RomFs};
use crate::title_id::{self, Kind};

/// The file a 3DS forwarder's RomFS names its game in.
const PATH_FILE: &str = "/path.txt";
/// Core metadata beside `path.txt` in a KGB core icon.
const CORE_FILE: &str = "/kgb-core.txt";
/// The file a Red Viper forwarder names its ROM in.
const FILENAME_FILE: &str = "/filename.txt";
/// How a read path starts: the DS side's SD card.
const SD_PREFIX: &str = "sd:/";
/// Card path prefixes accepted in `path.txt`.
const SD_PREFIXES: [&str; 2] = [SD_PREFIX, "sdmc:/"];
const BYTE_ORDER_MARK: char = '\u{FEFF}';
/// Far above any card path; longer text is refused.
const PATH_BYTES_MAX: usize = 514;
/// Far above a `kgb-core.txt`; longer files are ignored.
const CORE_BYTES_MAX: u64 = 1024;
const CORE_KEY_MAX: usize = 64;
const CORE_SCHEMA: &str = "1";
/// ROM endings accepted in Red Viper's `filename.txt`.
const RED_VIPER_ENDINGS: [&str; 2] = ["vb", "vboy"];
/// Extra DS ROM ending beyond the file-type table.
const DS_EXTRA_ENDINGS: [&str; 1] = ["ids"];
/// Folders holding GBA ROMs when an ending is archived.
const GBA_FOLDERS: [&str; 2] = ["/gba", "/roms/gba"];
/// RomFS metadata table cap during forwarder probing.
const PROBE_TABLES_MAX: u64 = 256 << 10;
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
    /// A 3DS title's RomFS, for `path.txt` or `filename.txt`.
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
    pub fn of(build: &Build, product: &str, facts: &Facts) -> Option<Probe> {
        match Kind::of(build.id) {
            Kind::DsiWare => Some(Probe::DsImage),
            Kind::Game if facts.has_table() => {
                (facts.of(build.id).is_none() || has_marker(build.id, product)).then_some(Probe::RomFs)
            }
            Kind::Game
                if build.size <= PROBE_BYTES_MAX
                    || has_marker(build.id, product)
                    || title_type::is_homebrew_code(product) =>
            {
                Some(Probe::RomFs)
            }
            Kind::Game | Kind::Update | Kind::Dlc | Kind::Other => None,
        }
    }
}

/// `rest`, what follows `sd:/` or `sdmc:/`, as a card path.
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
    let rest = SD_PREFIXES.iter().find_map(|prefix| line.strip_prefix(prefix)).ok_or(Failure::NotOnCard)?;
    on_card(rest)
}

/// Whether `key` is a safe core identifier.
fn is_core_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= CORE_KEY_MAX
        && key.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

/// Parses optional `/kgb-core.txt`; malformed text yields none.
pub fn parse_core(bytes: &[u8]) -> Option<CoreInfo> {
    let text = str::from_utf8(bytes).ok()?.trim_start_matches(BYTE_ORDER_MARK);
    let (mut schema, mut core, mut version, mut mode) = (None, None, None, None);
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = line.split_once('=')?;
        let (key, value) = (key.trim(), value.trim());
        match key {
            "schema" => schema = Some(value),
            "core" => {
                if !is_core_key(value) {
                    return None;
                }
                core = Some(value);
            }
            "core_ver" => version = Some(value.parse::<u16>().ok().filter(|ver| *ver > 0)?),
            "mode" => {
                mode = Some(match value {
                    "own" => CoreMode::Own,
                    "shared" => CoreMode::Shared,
                    _ => return None,
                });
            }
            _ => {}
        }
    }
    (schema == Some(CORE_SCHEMA)).then_some(())?;
    Some(CoreInfo { key: core?.to_string(), version, mode: mode? })
}

/// A Red Viper forwarder whose bundled ROM exists in `romfs`.
#[inline(never)]
#[optimize(size)]
fn from_red_viper(romfs: &RomFs) -> Option<Probed> {
    let bytes = card::read_capped(romfs, FILENAME_FILE, PATH_BYTES_MAX as u64).ok()?;
    let text = str::from_utf8(&bytes).ok()?;
    let line = text.trim_start_matches(BYTE_ORDER_MARK).lines().next()?;
    let rom = paths::normalize(line).filter(|path| path != "/")?;
    if !paths::has_extension(paths::name(&rom), &RED_VIPER_ENDINGS) {
        return None;
    }
    romfs.stat(&rom).ok().filter(|entry| !entry.is_folder)?;
    Some(Probed { path: String::new(), runner: Runner::RedViper })
}

/// What a 3DS title's RomFS names; none without one.
#[inline(never)]
#[optimize(size)]
pub fn from_romfs(file: Box<dyn FileRead>) -> Result<Option<Probed>, Failure> {
    let romfs = RomFs::with_max_tables(file, PROBE_TABLES_MAX);
    match card::read_capped(&romfs, PATH_FILE, PATH_BYTES_MAX as u64) {
        Ok(bytes) => {
            let path = from_line(&bytes)?;
            let core = card::read_capped(&romfs, CORE_FILE, CORE_BYTES_MAX).ok().and_then(|raw| parse_core(&raw));
            let runner = core.map_or(Runner::Card, Runner::Core);
            return Ok(Some(Probed { path, runner }));
        }
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => return Err(Failure::PathTooLong),
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::IsADirectory) => {}
        Err(_) => return Ok(None),
    }
    Ok(from_red_viper(&romfs))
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
#[inline(never)]
#[optimize(size)]
pub fn from_ds_image(file: &mut dyn FileRead) -> Result<Option<Probed>, Failure> {
    let prefix = SD_PREFIX.as_bytes();
    for at in PATH_FIELDS {
        let mut bytes = [0u8; SD_PREFIX.len() + PATH_FIELD_BYTES];
        if card::read_exact_at(file, at - prefix.len() as u64, &mut bytes).is_err() {
            continue;
        }
        if let Some(field) = bytes.strip_prefix(prefix)
            && let Some(path) = from_field(field)?
        {
            return Ok(Some(Probed::card(path)));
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
#[inline(never)]
#[optimize(size)]
pub fn read(source: &dyn TitleSource, nand: &Nand, build: &Build, probe: Probe) -> Result<Option<Probed>, Failure> {
    match probe {
        Probe::RomFs => source.romfs(build).map_or(Ok(None), from_romfs),
        Probe::DsImage => {
            let image = nand.get(source).map(|nand| ds_image(nand, build.id));
            image.and_then(Result::ok).map_or(Ok(None), |mut file| from_ds_image(file.as_mut()))
        }
    }
}

/// A probed forwarder before the card is looked at.
pub fn probed(probed: Probed) -> Arc<Starts> {
    Arc::new(Starts::probed(probed))
}

/// A forwarder's game, before the card is looked at.
pub fn starts(path: String) -> Arc<Starts> {
    probed(Probed::card(path))
}

/// The console system a forwarder's or icon's game belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Ds,
    Gba,
    Retro(System),
    /// A retro core icon whose ending matches no table row.
    RetroOther,
}

/// Resolves the system a single-match iterator yields, else none.
fn unique_system(mut systems: impl Iterator<Item = System>) -> Option<System> {
    let first = systems.next()?;
    systems.next().is_none().then_some(first)
}

/// The target system of `starts`, from runner and ROM path.
pub fn target(starts: &Starts) -> Target {
    if matches!(starts.runner, Runner::RedViper) {
        return Target::Retro(System::Vb);
    }
    let name = paths::name(&starts.path);
    if RomKind::Ds.holds(name) || paths::has_extension(name, &DS_EXTRA_ENDINGS) {
        return Target::Ds;
    }
    if RomKind::Gba.holds(name) {
        return Target::Gba;
    }
    if let Some(system) = System::of(&starts.path) {
        return Target::Retro(system);
    }
    let in_gba = GBA_FOLDERS.iter().any(|folder| paths::is_inside(folder, &starts.path));
    if let Runner::Core(info) = &starts.runner {
        if info.key == "mgba" && in_gba {
            return Target::Gba;
        }
        let by_core = |system: &System| system.cores().iter().any(|core| core.key == info.key);
        let exact = unique_system(System::ALL.into_iter().filter(|sys| by_core(sys) && sys.holds(name)));
        let folder = unique_system(
            System::ALL.into_iter().filter(|sys| by_core(sys) && paths::is_inside(sys.folder(), &starts.path)),
        );
        let only = exact.or(folder).or_else(|| unique_system(System::ALL.into_iter().filter(by_core)));
        return only.map_or(Target::RetroOther, Target::Retro);
    }
    if let Some(system) = unique_system(System::ALL.into_iter().filter(|system| system.holds(name))) {
        return Target::Retro(system);
    }
    if in_gba {
        return Target::Gba;
    }
    let folder = unique_system(System::ALL.into_iter().filter(|sys| paths::is_inside(sys.folder(), &starts.path)));
    folder.map_or(Target::RetroOther, Target::Retro)
}

/// Whether `game` is `path` or inside it, in any case.
pub fn holds(path: &str, game: &str) -> bool {
    paths::is_same(game, path) || paths::is_inside(path, game)
}

/// Whether `title`'s game is `path` or lies in it.
fn has_game_in(title: &Title, path: &str) -> bool {
    title.starts.as_ref().and_then(|starts| starts.card_path()).is_some_and(|game| holds(path, game))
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
