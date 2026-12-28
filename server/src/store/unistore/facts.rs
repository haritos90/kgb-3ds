//! An entry's `info`, worded as the signed table words it.

use std::io;

use super::Mark;
use super::values::{Value, Values};
use crate::homebrew::{Release, is_day, words};
use crate::store::details::{Details, MOST_BEFORE_BYTES, MOST_NOTES_BYTES, MOST_SHOTS, Shot, ShotLayout};
use crate::store::script::{MOST_LINK_BYTES, link};
use crate::store::words::{MOST_NAME_BYTES, Shape, named};

/// The keys read, in no order.
const KEYS: [&str; 15] = [
    "title",
    "version",
    "last_updated",
    "title_ids",
    "installed_files",
    "author",
    "category",
    "license",
    "stars",
    "description",
    "console",
    "wiki",
    "preinstall_message",
    "releasenotes",
    "screenshots",
];
/// Most IDs, files, categories or consoles taken of one app.
const MOST_ITEMS: usize = 32;
/// The longest description kept, in bytes.
const MOST_DESCRIPTION_BYTES: usize = 1024;
/// Bytes of the day a time starts with.
const DAY_BYTES: usize = 10;

/// An app's facts, its downloads left aside.
#[derive(Default)]
pub(super) struct Facts {
    pub(super) release: Release,
    pub(super) mark: Mark,
    pub(super) details: Details,
}

/// `text` single-spaced, without picture codes such as `:video_game:`.
#[optimize(size)]
fn plain(text: &str) -> String {
    let is_code = |part: &str| {
        !part.is_empty() && part.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'+' | b'-'))
    };
    let mut found = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(':') {
        found.push_str(before);
        match after.split_once(':') {
            Some((code, left)) if is_code(code) => {
                found.push(' ');
                rest = left;
            }
            _ => {
                found.push(':');
                rest = after;
            }
        }
    }
    found.push_str(rest);
    found.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The day that starts `text`: `2026-05-01 at 10:00 (UTC)`.
fn day(text: &str) -> String {
    text.get(..DAY_BYTES).filter(|day| is_day(day)).unwrap_or_default().into()
}

/// The next value as a link a script could follow.
fn address(values: &mut Values<'_>) -> io::Result<Option<String>> {
    Ok(values.whole_text(MOST_LINK_BYTES)?.and_then(|text| link(&text).ok()))
}

/// The items of the next list as cells, each once.
#[optimize(size)]
fn cells(values: &mut Values<'_>) -> io::Result<Vec<String>> {
    let (mut found, mut left) = (Vec::<String>::new(), MOST_ITEMS);
    values.list(&mut |value| {
        let Some(item) = value.whole_text(MOST_NAME_BYTES).filter(|_| left > 0) else { return };
        left -= 1;
        // An index row joins its items by `|`.
        let item = named(&item.replace('|', " "));
        if !item.is_empty() && !found.contains(&item) {
            found.push(item);
        }
    })?;
    found.shrink_to_fit();
    Ok(found)
}

/// The title IDs of the next list, each once.
fn ids(values: &mut Values<'_>) -> io::Result<Vec<u64>> {
    let (mut found, mut left) = (Vec::new(), MOST_ITEMS);
    values.list(&mut |value| {
        let id = value.number().and_then(|id| u32::try_from(id).ok());
        let Some(id) = id.map(u64::from).filter(|_| left > 0) else { return };
        left -= 1;
        if !found.contains(&id) {
            found.push(id);
        }
    })?;
    Ok(found)
}

/// The next value as a name; empty without one.
pub(super) fn name(values: &mut Values<'_>) -> io::Result<String> {
    Ok(named(&values.whole_text(MOST_NAME_BYTES)?.unwrap_or_default()))
}

/// The next value's text on one line, bounded.
fn short(values: &mut Values<'_>) -> io::Result<String> {
    Ok(named(&values.text()?.unwrap_or_default()))
}

/// The pictures of the next list.
#[optimize(size)]
fn shots(values: &mut Values<'_>) -> io::Result<Vec<Shot>> {
    let depth = values.depth();
    let mut shots = Vec::new();
    if matches!(values.value()?, Value::List) {
        loop {
            match values.value()? {
                Value::End => break,
                Value::Object => shots.extend(shot(values)?.filter(|_| shots.len() < MOST_SHOTS)),
                _ => {}
            }
            values.leave(depth + 1)?;
        }
    }
    values.leave(depth)?;
    Ok(shots)
}

/// One picture, its object open.
#[optimize(size)]
fn shot(values: &mut Values<'_>) -> io::Result<Option<Shot>> {
    let (mut picture, mut caption) = (None, None);
    while let Some(key) = values.key()? {
        match key.as_str() {
            "url" if picture.is_none() => picture = Some(address(values)?),
            "description" if caption.is_none() => caption = Some(short(values)?),
            _ => values.skip()?,
        }
    }
    Ok(picture.flatten().map(|link| Shot { link, caption: caption.unwrap_or_default(), layout: ShotLayout::Auto }))
}

impl Facts {
    /// The next value's facts; none unless it is an object.
    #[optimize(size)]
    pub(super) fn read(values: &mut Values<'_>) -> io::Result<Option<Facts>> {
        if !values.enters_object()? {
            return Ok(None);
        }
        let mut facts = Facts::default();
        let mut has_read = [false; KEYS.len()];
        while let Some(key) = values.key()? {
            match KEYS.iter().position(|known| *known == key) {
                // The first of two equal keys counts.
                Some(at) if !std::mem::replace(&mut has_read[at], true) => facts.take(&key, values)?,
                _ => values.skip()?,
            }
        }
        Ok(Some(facts))
    }

    fn take(&mut self, key: &str, values: &mut Values<'_>) -> io::Result<()> {
        let Facts { release, mark, details } = self;
        match key {
            "title" => release.name = name(values)?,
            "version" => release.version = name(values)?,
            "last_updated" => release.released = day(&values.text()?.unwrap_or_default()),
            "title_ids" => release.ids = ids(values)?,
            "installed_files" => {
                release.files = cells(values)?;
                release.files.retain(|file| words::is_path(file));
            }
            "author" => release.author = short(values)?,
            "category" => release.categories = cells(values)?,
            "license" => release.licence = short(values)?,
            "stars" => release.stars = values.number()?.and_then(|stars| u32::try_from(stars).ok()),
            "description" => {
                let text = plain(&values.text()?.unwrap_or_default());
                release.description = Shape::Line.cut(&text, MOST_DESCRIPTION_BYTES);
            }
            "console" => mark.consoles = cells(values)?,
            "wiki" => details.wiki = address(values)?,
            "preinstall_message" => {
                let text = Shape::Lines.cut(&values.text()?.unwrap_or_default(), MOST_BEFORE_BYTES);
                details.before = Some(text).filter(|text| !text.is_empty());
            }
            "releasenotes" => {
                details.notes = Shape::Lines.cut(&values.text()?.unwrap_or_default(), MOST_NOTES_BYTES);
            }
            "screenshots" => details.shots = shots(values)?,
            _ => values.skip()?,
        }
        Ok(())
    }
}
