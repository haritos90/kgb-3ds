//! A store's index: a line an app, beside its file.

use std::io;

use super::pass::Apps;
use super::{Catalogue, LeftOut, Mark};
use crate::card::{self, metadata};
use crate::homebrew::{Release, Releases};
use crate::platform::Fs;

/// The most bytes of rows; Universal-DB's take an eighth.
pub(super) const MOST_ROWS_BYTES: usize = 512 << 10;
/// Room for the head and the sum.
const MOST_FRAME_BYTES: usize = 256;
/// Opens the file; its digit moves with the layout.
const MAGIC: &str = "kgb-store-index-1";
/// Joins a cell's items, which never hold it.
const SEPARATOR: &str = "|";
const HEX: u32 = 16;

/// A store file's size and change time, which mark it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::store) struct Stamp {
    pub(in crate::store) size: u64,
    /// Zero when the card does not say.
    pub(in crate::store) mtime: u64,
}

impl Stamp {
    /// The stamp of the file at `path`; none without one.
    pub(in crate::store) fn of(fs: &dyn Fs, path: &str) -> io::Result<Option<Stamp>> {
        let entry = metadata(fs, path)?.filter(|entry| !entry.is_folder);
        Ok(entry.map(|entry| Stamp { size: entry.size, mtime: entry.mtime.unwrap_or(0) }))
    }
}

/// Adds an app's line to `rows`.
pub(super) fn add_row(rows: &mut String, release: &Release, mark: &Mark) {
    let ids: Vec<String> = release.ids.iter().map(|id| format!("{id:X}")).collect();
    let stars = release.stars.map_or_default(|stars| stars.to_string());
    let numbers = [mark.at.to_string(), mark.length.to_string(), mark.scripts.to_string()];
    let has_3ds_file = u8::from(mark.has_3ds_file).to_string();
    let cells = [
        &release.name,
        &release.version,
        &release.released,
        &release.author,
        &stars,
        &ids.join(SEPARATOR),
        &release.files.join(SEPARATOR),
        &release.categories.join(SEPARATOR),
        &mark.consoles.join(SEPARATOR),
        &has_3ds_file,
        &numbers[0],
        &numbers[1],
        &numbers[2],
    ];
    for cell in cells {
        rows.push_str(cell);
        rows.push('\t');
    }
    rows.pop();
    rows.push('\n');
}

/// A cell's items, none for an empty one.
fn items(cell: &str) -> impl Iterator<Item = &str> {
    cell.split(SEPARATOR).filter(|item| !item.is_empty())
}

fn texts(cell: &str) -> Vec<String> {
    items(cell).map(Into::into).collect()
}

/// The app of one line; none when it is damaged.
fn row(line: &str) -> Option<(Release, Mark)> {
    let cells: Vec<&str> = line.split('\t').collect();
    let cells: [&str; 13] = cells.try_into().ok()?;
    let [name, version, released, author, stars, ids, files, categories, consoles, has_3ds_file, at, length, scripts] =
        cells;
    let release = Release {
        name: name.into(),
        version: version.into(),
        released: released.into(),
        author: author.into(),
        stars: if stars.is_empty() { None } else { Some(stars.parse().ok()?) },
        ids: items(ids).map(|id| u64::from_str_radix(id, HEX).ok()).collect::<Option<_>>()?,
        files: texts(files),
        categories: texts(categories),
        ..Release::default()
    };
    let mark = Mark {
        at: at.parse().ok()?,
        length: length.parse().ok()?,
        consoles: texts(consoles),
        has_3ds_file: has_3ds_file == "1",
        scripts: scripts.parse().ok()?,
    };
    Some((release, mark))
}

/// The rows' catalogue; none when a line is damaged.
fn catalogue(rows: &str, stamp: Stamp, left_out: LeftOut) -> Option<Catalogue> {
    let (releases, marks): (Vec<Release>, Vec<Mark>) =
        rows.lines().map(row).collect::<Option<Vec<_>>>()?.into_iter().unzip();
    let skipped = left_out.unnamed.checked_add(left_out.doubled)?;
    Some(Catalogue { stamp, releases: Releases { releases, skipped }, marks, left_out })
}

/// Writes the index of the store file `stamp` marks.
pub(in crate::store) fn write(fs: &dyn Fs, path: &str, stamp: Stamp, apps: &Apps) -> io::Result<()> {
    let Apps { count, left_out: LeftOut { unnamed, doubled }, rows, .. } = apps;
    let head = format!("{MAGIC}\t{}\t{}\t{count}\t{unnamed}\t{doubled}\n", stamp.size, stamp.mtime);
    let mut sum = crc32fast::Hasher::new();
    sum.update(head.as_bytes());
    sum.update(rows.as_bytes());
    let foot = format!("{:08X}\n", sum.finalize());
    let part = card::write_part(fs, path, &[head.as_bytes(), rows.as_bytes(), foot.as_bytes()])?;
    card::replace_with(fs, &part, path)
}

/// The index at `path`; none when stale, damaged or missing.
pub(in crate::store) fn read(fs: &dyn Fs, path: &str, stamp: Stamp) -> io::Result<Option<Catalogue>> {
    let most = (MOST_ROWS_BYTES + MOST_FRAME_BYTES) as u64;
    match card::read_capped(fs, path, most) {
        Ok(bytes) => Ok(std::str::from_utf8(&bytes).ok().and_then(|text| parse(text, stamp))),
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::FileTooLarge) => Ok(None),
        Err(error) => Err(error),
    }
}

fn parse(text: &str, stamp: Stamp) -> Option<Catalogue> {
    let (body, sum) = text.strip_suffix('\n')?.rsplit_once('\n')?;
    let whole = &text[..=body.len()];
    if u32::from_str_radix(sum, HEX).ok()? != crc32fast::hash(whole.as_bytes()) {
        return None;
    }
    let (head, rows) = whole.split_once('\n')?;
    let cells: Vec<&str> = head.split('\t').collect();
    let [MAGIC, size, mtime, count, unnamed, doubled] = cells.as_slice() else { return None };
    if (Stamp { size: size.parse().ok()?, mtime: mtime.parse().ok()? }) != stamp {
        return None;
    }
    let left_out = LeftOut { unnamed: unnamed.parse().ok()?, doubled: doubled.parse().ok()? };
    let found = catalogue(rows, stamp, left_out)?;
    (count.parse() == Ok(found.marks.len())).then_some(found)
}

impl Apps {
    /// What the index of these apps will read as.
    pub(in crate::store) fn catalogue(&self, stamp: Stamp) -> Option<Catalogue> {
        catalogue(&self.rows, stamp, self.left_out)
    }
}
