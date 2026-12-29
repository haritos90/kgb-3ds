//! Finds a file in a GitHub project's newest release.

use std::io::{self, Read};

use super::fetch::{Web, fault, is_status};
use super::pattern::{Looks, Pattern};
use crate::failure::{Failure, Result};
use crate::install::link::Incoming;
use crate::json::read::{Error, Event, Limits, LongText, Reader};

const HOST: &str = "https://api.github.com/repos";
/// Statuses GitHub answers past its hourly limit.
const LIMITED: [u32; 2] = [403, 429];
/// Far more than one release and its files take.
const MOST_ANSWER_BYTES: u64 = 512 * 1024;
/// Longer texts are notes, which are passed over.
const LIMITS: Limits = Limits { depth: 16, text: 2048, long: LongText::Cut };

/// Where GitHub tells the release a step asks for.
fn address(project: &str, takes_prereleases: bool) -> String {
    // The list's first is the newest of any kind.
    let which = if takes_prereleases { "releases?per_page=1" } else { "releases/latest" };
    format!("{HOST}/{project}/{which}")
}

/// What a damaged answer means; the source's failure stays itself.
fn unread(error: Error) -> io::Error {
    match error {
        Error::Source(error) => error,
        Error::Cut | Error::Malformed(_) | Error::TooDeep => Failure::InvalidReply.invalid(),
    }
}

/// The next value, if it is a whole text.
fn text<R: Read>(reader: &mut Reader<R>) -> io::Result<Option<String>> {
    match reader.pull().map_err(unread)? {
        Some(Event::Text(text)) => Ok(text.whole().map(Into::into)),
        Some(Event::ObjectStart | Event::ArrayStart) => Err(Failure::InvalidReply.invalid()),
        _ => Ok(None),
    }
}

/// One file's name and address, its object begun.
fn asset<R: Read>(reader: &mut Reader<R>) -> io::Result<(Option<String>, Option<String>)> {
    let (mut name, mut link) = (None, None);
    loop {
        let key = match reader.pull().map_err(unread)? {
            Some(Event::Key(key)) => key.whole().unwrap_or_default().to_string(),
            _ => return Ok((name, link)),
        };
        match key.as_str() {
            "name" => name = text(reader)?,
            "browser_download_url" => link = text(reader)?,
            _ => reader.skip().map_err(unread)?,
        }
    }
}

/// The address of the first file `wanted` matches.
#[optimize(size)]
fn read(answer: impl Read, wanted: &Pattern, looks: &Looks) -> io::Result<Option<String>> {
    let mut reader = Reader::new(answer, LIMITS);
    let malformed = || Failure::InvalidReply.invalid();
    match reader.pull().map_err(unread)? {
        Some(Event::ObjectStart) => {}
        Some(Event::ArrayStart) => match reader.pull().map_err(unread)? {
            Some(Event::ObjectStart) => {}
            // A project without any release.
            Some(Event::ArrayEnd) => return Ok(None),
            _ => return Err(malformed()),
        },
        _ => return Err(malformed()),
    }
    loop {
        match reader.pull().map_err(unread)? {
            Some(Event::Key(key)) if key.whole() == Some("assets") => break,
            Some(Event::Key(_)) => reader.skip().map_err(unread)?,
            _ => return Err(malformed()),
        }
    }
    if !matches!(reader.pull().map_err(unread)?, Some(Event::ArrayStart)) {
        return Err(malformed());
    }
    // Nothing past these files is read.
    while let Some(Event::ObjectStart) = reader.pull().map_err(unread)? {
        if let (Some(name), Some(link)) = asset(&mut reader)?
            && wanted.is_whole(&name, looks)?
        {
            return Ok(Some(link));
        }
    }
    Ok(None)
}

/// The link of the newest release's first matching file.
#[optimize(size)]
pub fn find(web: &Web<'_>, project: &str, wanted: &Pattern, takes_prereleases: bool, looks: &Looks) -> Result<String> {
    let mut found = None;
    let asked = web.get(&address(project, takes_prereleases), &mut |length, body| {
        let mut incoming = Incoming::new(body, web.transfer.clone(), length);
        incoming.most = Some((MOST_ANSWER_BYTES, Failure::ReplyTooLarge));
        found = read(incoming, wanted, looks)?;
        Ok(0)
    });
    asked.map_err(|error| if is_status(&error, &LIMITED) { Failure::ReleaseLimit.into() } else { fault(error) })?;
    // The download checks the address as any other.
    Ok(found.ok_or(Failure::ReleaseFileMissing)?)
}
