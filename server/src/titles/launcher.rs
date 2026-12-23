//! Which app the card's homebrew launcher is.

use super::homebrew;
use crate::bytes::hex;
use crate::homebrew::Release;
use crate::homebrew::standing::{self, Standing, is_same_text};
use crate::homebrew::update::digest_of;
use crate::platform::Fs;
use crate::version::Version;
use crate::{paths, smdh};

/// What the console starts as its homebrew launcher.
const LAUNCHER_FILE: &str = "/boot.3dsx";

/// What the launcher's file says of its app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub standing: Standing,
    pub version: Option<String>,
    /// Its hash is the listed one's.
    pub is_listed: bool,
}

/// How a launcher names itself, and its app.
struct Named {
    /// Its short title, before the version.
    title: &'static str,
    /// A part of its publisher; empty fits every one.
    publisher: &'static str,
    app: &'static str,
}

/// The first that fits counts.
const LAUNCHERS: [Named; 3] = [
    Named { title: "Homebrew Menu", publisher: "Alexyo21", app: "The Pirate Launcher" },
    Named { title: "Homebrew Menu", publisher: "", app: "3ds-hbmenu" },
    Named { title: "GridLauncher", publisher: "", app: "GridLauncher" },
];

/// The launcher's file, as it was last read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launcher {
    size: u64,
    /// Seconds since 1970, when the card tells.
    written: Option<u64>,
    app: &'static str,
    /// As its title states it, such as `v2.4.4`; else empty.
    version: String,
    /// Its SHA-256 in hex; empty when it did not read.
    hash: String,
}

/// Whether the console starts `path` as its launcher.
pub fn is_launcher(path: &str) -> bool {
    paths::is_same(path, LAUNCHER_FILE)
}

/// The rest of `text` after `start`, whatever its case.
fn after<'a>(text: &'a str, start: &str) -> Option<&'a str> {
    let (own, rest) = text.split_at_checked(start.len())?;
    own.eq_ignore_ascii_case(start).then_some(rest)
}

/// The app that `title` and `publisher` tell, and its version.
fn named(title: &str, publisher: &str) -> Option<(&'static str, String)> {
    let publisher = publisher.to_lowercase();
    LAUNCHERS.iter().filter(|known| publisher.contains(&known.publisher.to_lowercase())).find_map(|known| {
        let version = after(title, known.title)?.trim();
        Some((known.app, version.to_string()))
    })
}

impl Launcher {
    /// Reads the card's launcher; `known` stays while its file does.
    #[optimize(size)]
    pub fn read(fs: &dyn Fs, known: Option<&Launcher>) -> Option<Launcher> {
        let entry = fs.stat(LAUNCHER_FILE).ok()?;
        let (size, written) = (entry.size, entry.mtime);
        // One that did not read whole is read again.
        let is_same = |old: &&Launcher| old.size == size && old.written == written && !old.hash.is_empty();
        if let Some(same) = known.filter(is_same) {
            return Some(same.clone());
        }
        let icon = homebrew::read_icon(fs, LAUNCHER_FILE).ok().flatten()?;
        let names = smdh::names(&icon, smdh::ENGLISH)?;
        let (app, version) = named(&names.name, &names.publisher)?;
        let hash = digest_of(fs, LAUNCHER_FILE).map_or_default(|digest| hex(&digest));
        Some(Launcher { size, written, app, version, hash })
    }

    /// Its app's place in the table.
    pub fn release(&self, releases: &[Release]) -> Option<usize> {
        releases.iter().position(|release| is_same_text(&release.name, self.app))
    }

    /// Its age beside `release`, and the version it is.
    pub fn told(&self, release: &Release) -> Told {
        let own = Version::parse(&self.version);
        // The listed file may name another version than its row.
        let is_listed = !release.launcher.is_empty() && after(&self.hash, &release.launcher).is_some();
        let is_named_alike = own.is_none() || own == Version::parse(&release.version);
        let version = if is_listed && is_named_alike { &release.version } else { &self.version };
        let standing = match own {
            _ if is_listed => Standing::Current,
            Some(own) => standing::version_standing(Some(release), own),
            None => standing::file_standing(Some(release), self.written),
        };
        Told { standing, version: Some(version.clone()).filter(|version| !version.is_empty()), is_listed }
    }
}

#[cfg(test)]
mod tests;
