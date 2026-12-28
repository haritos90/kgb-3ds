//! One pass that checks a store file, listing its apps.

use std::collections::HashSet;
use std::io;

use super::facts::{Facts, name};
use super::index::{MOST_ROWS_BYTES, line};
use super::values::{Value, Values, not_a_store};
use super::{Info, LeftOut, MOST_APPS, VERSIONS};
use crate::failure::Failure;
use crate::json::read::{Bytes, Event};
use crate::paths;
use crate::store::script::MOST_LINK_BYTES;

/// The files a 3DS installs or starts.
const FILES_3DS: [&str; 2] = ["cia", "3dsx"];

/// The apps a pass found.
#[derive(Default)]
pub(in crate::store) struct Apps {
    pub(in crate::store) info: Info,
    /// The index's rows as they are written.
    pub(super) rows: String,
    pub(in crate::store) count: usize,
    pub(super) left_out: LeftOut,
    /// Titles listed already.
    names: HashSet<String>,
}

/// Reads a whole store file; none at the revision `known`.
#[optimize(size)]
pub(in crate::store) fn read(source: &mut dyn Bytes, known: Option<i64>) -> io::Result<Option<Apps>> {
    let mut values = Values::new(source, MOST_LINK_BYTES);
    if !values.enters_object()? {
        return Err(not_a_store("byte 0"));
    }
    let (mut info, mut apps) = (None, None);
    while let Some(key) = values.key()? {
        match key.as_str() {
            "storeInfo" if info.is_none() => {
                let found = store_info(&mut values)?;
                // Nothing after these lines can matter.
                if known.is_some_and(|known| found.revision == known) {
                    return Ok(None);
                }
                info = Some(found);
            }
            "storeContent" if apps.is_none() => apps = Some(Apps::read(&mut values)?),
            _ => values.skip()?,
        }
    }
    // Reads the source to its end.
    values.next()?;
    let info = info.ok_or_else(|| not_a_store("storeInfo"))?;
    let apps = apps.ok_or_else(|| not_a_store("storeContent"))?;
    Ok(Some(Apps { info, ..apps }))
}

/// Reads a file of `storeInfo`'s lines alone.
pub(in crate::store) fn info(source: &mut dyn Bytes) -> io::Result<Info> {
    let mut values = Values::new(source, MOST_LINK_BYTES);
    let info = store_info(&mut values)?;
    values.next()?;
    Ok(info)
}

/// The next value as a store's own lines.
#[optimize(size)]
fn store_info(values: &mut Values<'_>) -> io::Result<Info> {
    if !values.enters_object()? {
        return Err(not_a_store("storeInfo"));
    }
    let (mut title, mut author, mut version, mut revision) = (None, None, None, None);
    let (mut info_link, mut link) = (None, None);
    while let Some(key) = values.key()? {
        match key.as_str() {
            "title" if title.is_none() => title = Some(name(values)?),
            "author" if author.is_none() => author = Some(name(values)?),
            "version" if version.is_none() => version = Some(values.number()?),
            "revision" if revision.is_none() => revision = Some(values.number()?),
            "infoURL" if info_link.is_none() => info_link = Some(values.whole_text(MOST_LINK_BYTES)?),
            "url" if link.is_none() => link = Some(values.whole_text(MOST_LINK_BYTES)?),
            _ => values.skip()?,
        }
    }
    let version = version.flatten().ok_or_else(|| not_a_store("storeInfo.version"))?;
    if !u64::try_from(version).is_ok_and(|version| VERSIONS.contains(&version)) {
        return Err(Failure::StoreVersion.io_with(io::ErrorKind::InvalidData, version.to_string()));
    }
    Ok(Info {
        title: title.filter(|title| !title.is_empty()).ok_or_else(|| not_a_store("storeInfo.title"))?,
        author: author.unwrap_or_default(),
        revision: revision.flatten().ok_or_else(|| not_a_store("storeInfo.revision"))?,
        info_link: info_link.flatten(),
        link: link.flatten(),
    })
}

/// Whether a 3DS would take a file called `name`.
fn is_3ds_file(name: &str) -> bool {
    paths::has_extension(name, &FILES_3DS)
}

impl Apps {
    /// The next value's entries, which must be a list.
    #[optimize(size)]
    fn read(values: &mut Values<'_>) -> io::Result<Apps> {
        if !matches!(values.value()?, Value::List) {
            return Err(not_a_store("storeContent"));
        }
        let mut apps = Apps::default();
        let inside = values.depth();
        loop {
            let facts = match values.value()? {
                Value::End => return Ok(apps),
                Value::Object => entry(values)?,
                _ => None,
            };
            values.leave(inside)?;
            apps.add(facts)?;
        }
    }

    #[optimize(size)]
    fn add(&mut self, facts: Option<Facts>) -> io::Result<()> {
        let Some(facts) = facts.filter(|facts| !facts.release.name.is_empty()) else {
            self.left_out.unnamed += 1;
            return Ok(());
        };
        if self.names.contains(&facts.release.name) {
            self.left_out.doubled += 1;
            return Ok(());
        }
        self.rows.push_str(&line(&facts.release, &facts.mark));
        self.names.insert(facts.release.name);
        self.count += 1;
        if self.count > MOST_APPS || self.rows.len() > MOST_ROWS_BYTES {
            return Err(Failure::StoreTooManyApps.invalid());
        }
        Ok(())
    }
}

/// An app's entry, its object open; none without facts.
#[optimize(size)]
fn entry(values: &mut Values<'_>) -> io::Result<Option<Facts>> {
    let at = values.offset() - 1;
    let mut facts = None;
    let (mut has_3ds_file, mut scripts) = (false, 0);
    while let Some(key) = values.key()? {
        match key.as_str() {
            "info" if facts.is_none() => facts = Some(Facts::read(values)?),
            "info" => values.skip()?,
            other => {
                let download = download(values)?;
                scripts += u32::from(download.has_steps);
                has_3ds_file |= download.has_3ds_file || is_3ds_file(other);
            }
        }
    }
    let length = u32::try_from(values.offset() - at).unwrap_or(u32::MAX);
    let mut facts = facts.flatten();
    if let Some(facts) = &mut facts {
        let mark = &mut facts.mark;
        (mark.at, mark.length, mark.scripts, mark.has_3ds_file) = (at, length, scripts, has_3ds_file);
    }
    Ok(facts)
}

/// What an entry's download offers.
#[derive(Default)]
struct Download {
    /// Steps as a list, or in an object's `script`.
    has_steps: bool,
    has_3ds_file: bool,
}

/// Looks through the next value, a download, keeping nothing.
fn download(values: &mut Values<'_>) -> io::Result<Download> {
    let outside = values.depth();
    let (mut found, mut is_script) = (Download::default(), true);
    loop {
        let is_top = values.depth() == outside + 1;
        match values.next()? {
            Some(Event::ArrayStart) => found.has_steps |= is_script,
            Some(Event::Key(key)) => {
                found.has_3ds_file |= is_3ds_file(key.text);
                is_script = is_top && key.text == "script";
                continue;
            }
            Some(Event::Text(text)) => found.has_3ds_file |= is_3ds_file(text.text),
            _ => {}
        }
        is_script = false;
        if values.depth() <= outside {
            return Ok(found);
        }
    }
}
