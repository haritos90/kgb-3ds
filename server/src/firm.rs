//! Programs the console boots as FIRMs: Luma3DS and its payloads.

pub mod agb;
pub mod patching;
pub(crate) mod search;

use crate::card::{self, dirs};
use crate::homebrew::standing::{self, Standing};
use crate::homebrew::{Release, known};
use crate::paths;
use crate::platform::{Entry, Fs};
use crate::state::Transfer;
use crate::version::Version;

use self::patching::GamePatching;

/// Files read from one folder.
const FILES_MAX: usize = 64;
const EXTENSION: &str = "firm";
/// Joins a button to its payload, as in `x_GodMode9.firm`.
const BUTTON_JOIN: char = '_';
/// Luma3DS versions from this major on keep `config.ini`.
const INI_MAJOR_MIN: u32 = 11;

/// Whether `path` names a FIRM file.
pub fn is_firm(path: &str) -> bool {
    paths::has_extension(path, &[EXTENSION])
}

/// Luma3DS as its kernel reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Luma {
    pub name: String,
    pub version: Version,
    /// The first eight hex digits of its commit, when told.
    pub commit: Option<u32>,
    /// Whether its settings are on the SD card, when told.
    pub uses_sd: Option<bool>,
    /// What its settings file on the card saves.
    pub game_patching: GamePatching,
}

impl Luma {
    /// From the version, packed as `SYSTEM_VERSION` is, and the commit.
    pub fn decode(packed: u32, commit: Option<u32>) -> Luma {
        Luma { name: known::LUMA.into(), version: Version::of_system(packed), commit, ..Luma::default() }
    }

    /// As Luma3DS shows it, such as `1a2b3c4d`.
    pub fn commit_text(&self) -> Option<String> {
        self.commit.map(|commit| format!("{commit:08x}"))
    }

    /// Whether this version keeps `config.ini`, not `config.bin`.
    pub fn uses_ini(&self) -> bool {
        self.version.major >= INI_MAJOR_MIN
    }
}

/// A FIRM file on the card.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FirmFile {
    pub path: String,
    pub size: u64,
    /// Seconds since 1970, when the card tells.
    pub written: Option<u64>,
    /// The program its build names, such as `GodMode9`; else empty.
    pub title: String,
    /// The version its build carries, such as `v2.2.3`; else empty.
    pub version: String,
}

impl FirmFile {
    /// The file's name, without its folder.
    pub fn file_name(&self) -> &str {
        paths::name(&self.path)
    }

    /// The program's name, else the file's.
    pub fn name(&self) -> &str {
        if self.title.is_empty() { self.file_name() } else { &self.title }
    }

    /// Whether it sits right in Luma3DS's payloads folder.
    pub fn is_payload(&self) -> bool {
        paths::parent(&self.path).eq_ignore_ascii_case(dirs::PAYLOADS)
    }
}

/// A program booted as a FIRM.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Firm {
    /// The Luma3DS running now.
    Luma(Luma),
    File(FirmFile),
}

impl Firm {
    pub fn name(&self) -> &str {
        match self {
            Firm::Luma(luma) => &luma.name,
            Firm::File(file) => file.name(),
        }
    }

    /// The installed version; none when only the file's day tells.
    pub fn version(&self) -> Option<Version> {
        match self {
            Firm::Luma(luma) => Some(luma.version),
            Firm::File(file) => Version::parse(&file.version),
        }
    }

    /// None for the running Luma3DS.
    pub fn file(&self) -> Option<&FirmFile> {
        match self {
            Firm::Luma(_) => None,
            Firm::File(file) => Some(file),
        }
    }

    pub fn size(&self) -> u64 {
        self.file().map_or(0, |file| file.size)
    }

    pub fn written(&self) -> Option<u64> {
        self.file().and_then(|file| file.written)
    }
}

/// A file to read; `is_listed` shows it unnamed.
struct Candidate {
    path: String,
    entry: Entry,
    is_listed: bool,
}

/// Files in the payloads folder, and Luma3DS's own when idle.
fn candidates(fs: &dyn Fs, has_luma: bool) -> Vec<Candidate> {
    let boot = (!has_luma).then(|| fs.stat(known::BOOT_FIRM).ok()).flatten();
    let boot = boot.map(|entry| Candidate { path: known::BOOT_FIRM.into(), entry, is_listed: false });
    let payloads = card::listed(fs, dirs::PAYLOADS)
        .into_iter()
        .filter(|entry| !entry.is_folder && paths::has_extension(&entry.name, &[EXTENSION]))
        .take(FILES_MAX)
        .map(|entry| Candidate { path: paths::join(dirs::PAYLOADS, &entry.name), entry, is_listed: true });
    boot.into_iter().chain(payloads).collect()
}

/// Luma3DS, then its payloads; unchanged `old` files kept.
pub fn scan(fs: &dyn Fs, luma: Option<Luma>, old: &[Firm], job: &Transfer) -> Vec<Firm> {
    let luma = luma.map(|luma| {
        let uses_sd = luma.uses_sd.filter(|_| luma.uses_ini());
        Luma { game_patching: patching::read(fs, uses_sd), ..luma }
    });
    let files = candidates(fs, luma.is_some());
    job.add_total(files.len() as u64);
    let mut buffer = vec![0u8; search::CHUNK_BYTES];
    let files = (files.iter())
        .take_while(|_| !job.is_cancelled())
        .inspect(|_| job.add(1))
        .map(|candidate| (read(fs, candidate, old, &mut buffer), candidate.is_listed))
        .filter(|(file, is_listed)| *is_listed || !file.title.is_empty())
        .inspect(|_| {
            job.found_one();
        });
    luma.map(Firm::Luma).into_iter().chain(files.map(|(file, _)| Firm::File(file))).collect()
}

/// The file's facts and the version its build carries.
fn read(fs: &dyn Fs, candidate: &Candidate, old: &[Firm], buffer: &mut [u8]) -> FirmFile {
    let (path, entry) = (&candidate.path, &candidate.entry);
    let written = entry.mtime.or_else(|| fs.stat(path).ok().and_then(|found| found.mtime));
    let is_same = |old: &&FirmFile| old.path == *path && old.size == entry.size && old.written == written;
    if let Some(same) = old.iter().filter_map(Firm::file).find(is_same) {
        return same.clone();
    }
    let markers = known::MARKED_FIRMS.map(|(_, marker)| marker);
    let marked = fs.open(path).and_then(|mut file| search::marked_version(file.as_mut(), buffer, &markers));
    let found = marked.ok().flatten().map(|(at, version)| (known::MARKED_FIRMS[at].0.to_string(), version));
    let (title, version) = found.unwrap_or_default();
    FirmFile { path: path.clone(), size: entry.size, written, title, version }
}

/// Where `releases` lists the program: by name, else file name.
pub fn release_of(releases: &[Release], firm: &Firm) -> Option<usize> {
    let by_name = |name: &str| releases.iter().position(|release| standing::is_same_text(&release.name, name));
    let Firm::File(file) = firm else { return by_name(firm.name()) };
    let by_file = || {
        let name = file.file_name();
        releases.iter().position(|release| release.file_names().any(|known| is_payload_of(name, known)))
    };
    (!file.title.is_empty()).then(|| by_name(&file.title)).flatten().or_else(by_file)
}

/// `name` is `known`, or `known` bound to a button.
fn is_payload_of(name: &str, known: &str) -> bool {
    let bound = name.split_once(BUTTON_JOIN).is_some_and(|(_, rest)| standing::is_same_text(rest, known));
    bound || standing::is_same_text(name, known)
}

/// Whether the program is open_agb_firm, which starts GBA games.
pub fn is_agb_firm(firm: &Firm) -> bool {
    firm.file().is_some_and(|file| is_payload_of(file.file_name(), known::AGB_FIRM_FILE))
}

/// By the build's version, else by the file's day.
pub fn standing(release: Option<&Release>, firm: &Firm) -> Standing {
    match firm.version() {
        Some(version) => standing::version_standing(release, version),
        None => standing::file_standing(release, firm.written()),
    }
}

#[cfg(test)]
mod tests;
