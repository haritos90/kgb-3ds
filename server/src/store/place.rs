//! Where a script may write, move and delete.

use std::io;

use super::words::{is_hidden, named};
use crate::card::dirs;
use crate::card::{TITLE_DATA, former};
use crate::failure::{Failure, Fault};
use crate::paths;
use crate::title_id;

/// The longest path taken, in bytes.
pub const MOST_PATH_BYTES: usize = 240;
/// The card's own name, optional before a path.
const CARD: &str = "sdmc:";
/// Folder words that start a path, and their meanings.
const WORDS: [(&str, &str); 4] =
    [("%3DSX%", dirs::HOMEBREW), ("%NDS%", ""), ("%ARCHIVE_DEFAULT%", ""), ("%FIRM%", PAYLOADS)];
/// Start-up programs that Luma3DS offers.
const PAYLOADS: &str = "/luma/payloads";
/// Folders no script may reach.
const CLOSED: [&str; 2] = [TITLE_DATA, dirs::APP];
const LUMA: &str = "/luma";
/// Luma3DS's plugins, most of them free to change.
const PLUGINS: &str = "/luma/plugins";
/// A plugin for every title, and what names one.
const LOADED_EVERYWHERE: [&str; 2] = ["/luma/plugins/default.3gx", "/luma/plugins/user_param.bin"];
/// Game patches, one folder for each title.
const PATCHES: &str = "/luma/titles";
/// Rosalina's cheats, one file for each title.
const CHEATS: &str = "/cheats";
/// Folders whose every change is named first.
const NAMED: [&str; 3] = [LUMA, "/gm9", "/private"];
/// Kinds of files that are a program each.
const PROGRAMS: &[&str] = &["3dsx", "nds", "dsi", "cia", "firm"];
/// Start-up programs, by extension; the second is its short form.
const PROGRAM: [&str; 2] = ["firm", "fir"];
/// What the console starts first: no removal takes them.
const START_FILES: [&str; 2] = ["/boot.firm", "/boot.3dsx"];
/// Luma3DS's settings.
const LUMA_CONFIG: &str = "/luma/config.ini";

/// The refusal of `path`, which the detail names.
fn refused(path: &str) -> Fault {
    Fault { failure: Failure::ScriptPath, detail: Some(named(path)) }
}

/// Whether the file `path` is a program.
pub fn is_program(path: &str) -> bool {
    paths::has_extension(path, PROGRAMS)
}

/// Whether `path` is `folder` or inside it.
fn is_within(folder: &str, path: &str) -> bool {
    paths::is_same(folder, path) || paths::is_inside(folder, path)
}

/// Whether `text` still holds a word such as `%NAME%`.
fn has_word(text: &str) -> bool {
    let is_word = |part: &str| {
        !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    };
    let parts: Vec<&str> = text.split('%').collect();
    parts.len() > 2 && parts[1..parts.len() - 1].iter().any(|part| is_word(part))
}

/// `text` as a card path with its word replaced.
fn expanded(text: &str) -> Option<String> {
    let word = WORDS.iter().find_map(|(word, folder)| Some((text.strip_prefix(word)?, *folder)));
    let (rest, folder) = word.unwrap_or((text.strip_prefix(CARD).unwrap_or(text), ""));
    // Only a slash may follow a word.
    ((rest.starts_with('/') || (rest.is_empty() && word.is_some())) && !has_word(rest))
        .then(|| format!("{folder}{rest}"))
}

/// Whether the card takes `name` and nothing in it hides.
fn is_plain(name: &str) -> bool {
    paths::is_valid_name(name) && !name.chars().any(is_hidden)
}

/// Whether the card takes `path` as it is written.
fn is_clean(path: &str) -> bool {
    path.len() <= MOST_PATH_BYTES && path.strip_prefix('/').is_some_and(|rest| rest.split('/').all(is_plain))
}

/// Whether `path` lies in a folder no script may reach.
fn is_closed(path: &str) -> bool {
    let first = path.split('/').nth(1).unwrap_or_default();
    // A short name may stand for a closed folder.
    CLOSED.iter().any(|folder| is_within(folder, path))
        || former::in_app_folder(path).is_some()
        || paths::is_short_name(first)
}

/// Whether a closed folder lies inside `path`.
fn holds_closed(path: &str) -> bool {
    path == "/" || CLOSED.iter().any(|folder| paths::is_inside(path, folder))
}

/// The name inside `folder` that is or holds `path`.
pub(super) fn entry<'p>(folder: &str, path: &'p str) -> Option<&'p str> {
    path.split('/').nth(folder.split('/').count()).filter(|_| paths::is_inside(folder, path))
}

/// Whether `path` lies in an ordinary title's folder in `folder`.
fn is_of_title(folder: &str, path: &str) -> bool {
    entry(folder, path).and_then(title_id::parse).is_some_and(|title| !title_id::is_system(title))
}

/// Whether `path` is a plugin or patches an ordinary title.
fn is_open_in_luma(path: &str) -> bool {
    is_within(PLUGINS, path) || is_of_title(PATCHES, path)
}

/// Whether Luma3DS loads `path` into every title.
fn is_loaded_everywhere(path: &str) -> bool {
    LOADED_EVERYWHERE.iter().any(|file| may_name(path, file))
}

/// Whether Luma3DS loads `path` into this app.
fn is_loaded_here(path: &str) -> bool {
    let is_ours = |title: &str| title_id::parse(title) == Some(title_id::OWN) || paths::is_short_name(title);
    is_loaded_everywhere(path)
        || [PLUGINS, PATCHES].iter().any(|folder| entry(folder, path).is_some_and(is_ours))
        || entry(CHEATS, path).is_some_and(|file| is_ours(paths::stem(file)))
}

/// Why a store's script may not change `path`.
pub fn refusal(path: &str, is_signed: bool) -> Option<Fault> {
    // Luma3DS reads what lies there beside the titles' folders.
    let is_loose = || paths::is_inside(PLUGINS, path) && !is_of_title(PLUGINS, path);
    let is_kept = !is_signed && (is_guarded(path) || is_loaded_here(path) || is_loose());
    is_kept.then(|| Fault { failure: Failure::ScriptUnsigned, detail: Some(path.into()) })
}

/// Whether `path` may name `file`, by short names too.
pub fn may_name(path: &str, file: &str) -> bool {
    let mut parts = file.split('/');
    let is_part = |part: &str, own: &str| paths::is_same(part, own) || paths::is_short_name(part);
    path.split('/').all(|part| parts.next().is_some_and(|own| is_part(part, own))) && parts.next().is_none()
}

/// Whether `path` is named by itself, never by its folder.
pub fn is_named_alone(path: &str) -> bool {
    paths::has_extension(paths::name(path), &PROGRAM)
        || is_loaded_everywhere(path)
        || START_FILES.iter().chain([&LUMA_CONFIG]).any(|file| paths::is_same(file, path))
}

/// Whether changing `path` is named before the script runs.
pub fn is_guarded(path: &str) -> bool {
    is_named_alone(path) || (NAMED.iter().any(|folder| is_within(folder, path)) && !is_open_in_luma(path))
}

/// Whether the console starts from `path`: no removal takes it.
pub fn is_start_file(path: &str) -> bool {
    START_FILES.iter().any(|file| paths::is_same(file, path)) || is_within(PAYLOADS, path)
}

/// The title that the patch at `path` changes.
pub fn patched(path: &str) -> Option<u64> {
    entry(PATCHES, path).and_then(title_id::parse)
}

/// The file `text` names, if a script may reach it.
pub fn file(text: &str) -> Result<String, Fault> {
    let path = expanded(text).filter(|path| is_clean(path)).ok_or_else(|| refused(text))?;
    if is_closed(&path) || holds_closed(&path) { Err(refused(text)) } else { Ok(path) }
}

/// Like `file`, for a folder; one slash may end it.
pub fn folder(text: &str) -> Result<String, Fault> {
    file(text.strip_suffix('/').unwrap_or(text)).map_err(|_| refused(text))
}

/// A folder to make, which may hold the app's own.
pub fn new_folder(text: &str) -> Result<String, Fault> {
    let path = expanded(text.strip_suffix('/').unwrap_or(text)).filter(|path| is_clean(path));
    path.filter(|path| !is_closed(path)).ok_or_else(|| refused(text))
}

/// Where an app keeps saves; `./` starts one beside it.
pub fn saves(text: &str) -> Result<String, Fault> {
    let beside = text.strip_prefix('.').filter(|rest| rest.starts_with('/'));
    let folder = Output::parse(beside.unwrap_or(text)).map_err(|_| refused(text))?;
    Ok(format!("{}{}/", if beside.is_some() { "." } else { "" }, folder.start()))
}

/// Where an archive's files go: the start of their paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output(String);

impl Output {
    pub fn parse(text: &str) -> Result<Output, Fault> {
        let start = expanded(text).ok_or_else(|| refused(text))?;
        let whole = start.strip_suffix('/').unwrap_or(&start);
        let is_allowed = whole.is_empty() || (is_clean(whole) && !is_closed(whole));
        if is_allowed { Ok(Output(start)) } else { Err(refused(text)) }
    }

    /// Where a file goes whose name ends in `rest`.
    pub fn at(&self, rest: &str) -> io::Result<String> {
        let mut path = String::with_capacity(self.0.len() + rest.len() + 1);
        for part in [&self.0, rest].concat().split(['/', '\\']).filter(|part| !part.is_empty()) {
            if !is_plain(part) {
                return Err(Failure::ArchiveNameRefused.io_with(io::ErrorKind::InvalidData, named(part)));
            }
            path.push('/');
            path.push_str(part);
        }
        if path.len() > MOST_PATH_BYTES {
            return Err(Failure::PathTooLong.io(io::ErrorKind::InvalidFilename));
        }
        if is_closed(&path) {
            return Err(Failure::ScriptPath.io_with(io::ErrorKind::PermissionDenied, path));
        }
        Ok(if path.is_empty() { "/".into() } else { path })
    }

    /// Whether a file may go to `path`.
    pub fn may_fill(&self, path: &str) -> bool {
        paths::folded(path).collect::<String>().starts_with(&paths::folded(&self.0).collect::<String>())
    }

    /// Its text, without a slash at its end.
    pub fn start(&self) -> &str {
        self.0.strip_suffix('/').unwrap_or(&self.0)
    }
}

#[cfg(test)]
mod tests;
