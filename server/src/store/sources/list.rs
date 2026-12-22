//! The added stores' list, a line a store.

use std::io;

use super::identity::{StoreId, address};
use super::{MOST_STORES, Source};
use crate::card::{self, dirs};
use crate::failure::{Failure, Fault};
use crate::platform::Fs;
use crate::storage::STORES_FILE;
use crate::store::details::unescape;
use crate::store::note::escaped;

/// The most bytes read: eight stores of the longest addresses.
const MOST_BYTES: u64 = 64 << 10;

/// A store's line; none when it is damaged.
fn source(line: &str) -> Option<Source> {
    let cells: Vec<String> = line.split('\t').map(unescape).collect::<Option<_>>()?;
    let [link, title, author, revision, info_link, checked, failure, detail] = <[String; 8]>::try_from(cells).ok()?;
    // Anyone can edit the file: its addresses are checked.
    let link = address(&link).ok()?;
    let filled = |cell: String| Some(cell).filter(|cell| !cell.is_empty());
    let fault = filled(failure).map(|key| {
        let failure = Failure::of_key(&key).unwrap_or(Failure::Failed);
        Fault { failure, detail: filled(detail) }
    });
    Some(Source {
        id: StoreId::of(&link),
        link,
        title,
        author,
        revision: revision.parse().ok()?,
        info_link: filled(info_link),
        checked: checked.parse().ok()?,
        fault,
    })
}

fn line(source: &Source) -> String {
    let Source { link, title, author, revision, info_link, checked, fault, .. } = source;
    let failure = fault.as_ref().map_or("", |fault| fault.failure.key());
    let detail = fault.as_ref().and_then(|fault| fault.detail.as_deref()).unwrap_or_default();
    let (revision, checked) = (revision.to_string(), checked.to_string());
    let info_link = info_link.as_deref().unwrap_or_default();
    let cells = [link, title, author, &revision, info_link, &checked, failure, detail].map(escaped);
    cells.join("\t") + "\n"
}

/// The stores listed; none without a file.
pub(super) fn read(fs: &dyn Fs) -> io::Result<Vec<Source>> {
    let bytes = match card::read_capped(fs, STORES_FILE, MOST_BYTES) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        read => read?,
    };
    let mut found: Vec<Source> = Vec::new();
    for source in String::from_utf8_lossy(&bytes).lines().filter_map(source) {
        if found.len() < MOST_STORES && !found.iter().any(|kept| kept.id == source.id) {
            found.push(source);
        }
    }
    Ok(found)
}

pub(super) fn write(fs: &dyn Fs, sources: &[Source]) -> io::Result<()> {
    let text: String = sources.iter().map(line).collect();
    card::ensure_dirs(fs, dirs::APP)?;
    card::write_whole(fs, STORES_FILE, text.as_bytes())
}
