//! The added stores' list, a line a store.

use std::io;

use super::identity::{StoreId, address, own_info};
use super::{Source, join};
use crate::card::{self, app_path, dirs, metadata};
use crate::failure::{Failure, Fault};
use crate::platform::Fs;
use crate::state::{Note, State};
use crate::storage::STORES_FILE;
use crate::store::details::unescape;
use crate::store::note::escaped;
use crate::store::words::named;

/// The most bytes read: eight stores of the longest addresses.
const MOST_BYTES: u64 = 64 << 10;
/// Where a list too large to read goes.
const BAD_FILE: &str = app_path!("/stores-v1.bad");

/// What the card's list holds.
#[derive(Default)]
pub(super) struct Listed {
    pub(super) sources: Vec<Source>,
    /// Whether it is there and every line reads.
    pub(super) is_whole: bool,
}

/// A store's line; none when it is damaged.
#[optimize(size)]
fn source(line: &str) -> Option<Source> {
    let cells: Vec<String> = line.split('\t').map(unescape).collect::<Option<_>>()?;
    let [link, title, author, revision, info_link, checked, failure, detail] = <[String; 8]>::try_from(cells).ok()?;
    // Anyone can edit the file: its texts are checked again.
    let link = address(&link).ok()?;
    let filled = |cell: String| Some(cell).filter(|cell| !cell.is_empty());
    let fault = filled(failure).map(|key| {
        let failure = Failure::of_key(&key).unwrap_or(Failure::Failed);
        Fault { failure, detail: filled(named(&detail)) }
    });
    Some(Source {
        id: StoreId::of(&link),
        info_link: own_info(&link, info_link),
        link,
        is_new: false,
        title: named(&title),
        author: named(&author),
        revision: revision.parse().ok()?,
        checked: checked.parse().ok()?,
        fault,
    })
}

#[optimize(size)]
fn line(source: &Source) -> String {
    let Source { link, title, author, revision, info_link, checked, fault, .. } = source;
    let failure = fault.as_ref().map_or("", |fault| fault.failure.key());
    let detail = fault.as_ref().and_then(|fault| fault.detail.as_deref()).unwrap_or_default();
    let info_link = info_link.as_deref().unwrap_or_default();
    let [link, title, author, info_link, detail] = [link, title, author, info_link, detail].map(escaped);
    format!("{link}\t{title}\t{author}\t{revision}\t{info_link}\t{checked}\t{failure}\t{detail}\n")
}

/// The stores listed; none without a file.
#[optimize(size)]
pub(super) fn read(fs: &dyn Fs, state: &State) -> io::Result<Listed> {
    let Some(found) = card::put_back(fs, STORES_FILE)? else { return Ok(Listed::default()) };
    if found.size > MOST_BYTES {
        state.log(Note::list_failed(STORES_FILE, Failure::TooLarge));
        if metadata(fs, BAD_FILE)?.is_some() {
            card::remove(fs, BAD_FILE)?;
        }
        fs.rename(STORES_FILE, BAD_FILE)?;
        state.log(Note::renamed(BAD_FILE));
        return Ok(Listed::default());
    }
    let bytes = card::read_capped(fs, STORES_FILE, MOST_BYTES)?;
    let mut listed = Listed { sources: Vec::new(), is_whole: true };
    for line in String::from_utf8_lossy(&bytes).lines() {
        let Some(source) = source(line) else {
            listed.is_whole = false;
            continue;
        };
        join(&mut listed.sources, source);
    }
    Ok(listed)
}

/// Writes the stores that were fetched once.
#[optimize(size)]
pub(super) fn write(fs: &dyn Fs, sources: &[Source]) -> io::Result<()> {
    let text: String = sources.iter().filter(|source| !source.is_new).map(line).collect();
    card::ensure_dirs(fs, dirs::APP)?;
    card::write_whole(fs, STORES_FILE, text.as_bytes())
}
