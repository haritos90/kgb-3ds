//! XML properties and advisory locks; PROPFIND answers a fixed set.

use std::fmt::{self, Write as _};

use crate::card::{metadata, parent_exists};
use crate::ctx::Runtime;
use crate::failure::{Failure, Result};
use crate::http::media::{self, XML_TYPE};
use crate::http::{Connection, Reply, Request, Status, etag};
use crate::paths;
use crate::platform::{Entry, Space};
use crate::time::http_date;
use crate::vfs::{Step, entry_at, walk};

/// The largest XML body a request may send.
const MAX_XML_BYTES: usize = 16 * 1024;
/// What clients are told a lock lasts.
const LOCK_SECS: u32 = 3600;
/// The one kind of lock granted.
const SUPPORTED_LOCK: &str = "<D:supportedlock><D:lockentry><D:lockscope><D:exclusive/></D:lockscope><D:locktype><D:write/></D:locktype></D:lockentry></D:supportedlock>";
/// The answer to a PROPFIND of every level.
const FINITE_DEPTH: &str =
    "<?xml version=\"1.0\" encoding=\"utf-8\"?><D:error xmlns:D=\"DAV:\"><D:propfind-finite-depth/></D:error>";

/// Writes what it is given with XML's special characters escaped.
struct Escaped<'a, 'b>(&'a mut fmt::Formatter<'b>);

impl fmt::Write for Escaped<'_, '_> {
    #[optimize(speed)]
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut plain = 0;
        for (at, byte) in text.bytes().enumerate() {
            let escaped = match byte {
                b'&' => "&amp;",
                b'<' => "&lt;",
                b'>' => "&gt;",
                b'"' => "&quot;",
                b'\'' => "&apos;",
                _ => continue,
            };
            self.0.write_str(&text[plain..at])?;
            self.0.write_str(escaped)?;
            plain = at + 1;
        }
        self.0.write_str(&text[plain..])
    }
}

/// `text` with XML's special characters escaped.
fn xml(text: impl fmt::Display) -> impl fmt::Display {
    fmt::from_fn(move |formatter| write!(Escaped(formatter), "{text}"))
}

pub(crate) fn propfind<'a>(
    runtime: &'a Runtime,
    request: &'a Request,
    _: &mut Connection,
    path: &'a str,
) -> Result<Reply<'a>> {
    let entry = entry_at(runtime, path)?;
    let depth = match request.header("depth") {
        Some("0") => 0,
        Some("1") => 1,
        Some("infinity") | None => {
            let refused = Reply::refusal(Failure::InfiniteDepth);
            return Ok(refused.header("Content-Type", XML_TYPE).text(FINITE_DEPTH));
        }
        Some(_) => return Err(Failure::InvalidDepth.into()),
    };
    let root_space = if path == "/" { Some(runtime.fs.space()?) } else { None };
    let reply = Reply::new(Status::MULTI_STATUS).header("Content-Type", XML_TYPE);
    Ok(reply.stream(None, move |out| {
        out.chunk("<?xml version=\"1.0\" encoding=\"utf-8\"?><D:multistatus xmlns:D=\"DAV:\">")?;
        walk(runtime, path, &entry, depth, &mut |at, step| {
            let Step::Entry(entry) = step else { return Ok(()) };
            let space = if at == "/" { root_space } else { None };
            Ok(out.chunk_fmt(format_args!("{}", properties(at, entry, space, at == path)))?)
        })?;
        Ok(out.chunk("</D:multistatus>")?)
    }))
}

/// One entry's `response` element; the asked one names locks.
fn properties<'a>(path: &'a str, entry: &'a Entry, space: Option<Space>, is_asked: bool) -> impl fmt::Display + 'a {
    fmt::from_fn(move |formatter| {
        write!(
            formatter,
            "<D:response><D:href>{}</D:href><D:propstat><D:prop><D:displayname>{}</D:displayname><D:resourcetype>{}</D:resourcetype>",
            xml(paths::href(path, entry.is_folder)),
            xml(&entry.name),
            if entry.is_folder { "<D:collection/>" } else { "" }
        )?;
        if !entry.is_folder {
            write!(
                formatter,
                "<D:getcontentlength>{}</D:getcontentlength><D:getcontenttype>{}</D:getcontenttype>",
                entry.size,
                media::of_file(path)
            )?;
        }
        if let Some(mtime) = entry.mtime {
            write!(formatter, "<D:getlastmodified>{}</D:getlastmodified>", http_date(mtime))?;
        }
        if let Some(tag) = etag(entry).filter(|_| !entry.is_folder) {
            write!(formatter, "<D:getetag>{}</D:getetag>", xml(tag))?;
        }
        if let Some(space) = space {
            write!(
                formatter,
                "<D:quota-available-bytes>{}</D:quota-available-bytes><D:quota-used-bytes>{}</D:quota-used-bytes>",
                space.free,
                space.total.saturating_sub(space.free)
            )?;
        }
        if is_asked {
            formatter.write_str(SUPPORTED_LOCK)?;
        }
        formatter.write_str("</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>")
    })
}

/// Namespace declarations in `body`, each prefix once.
fn namespaces(body: &str) -> Vec<(&str, &str)> {
    let mut found: Vec<(&str, &str)> = Vec::new();
    for part in body.split("xmlns").skip(1) {
        let Some((name, rest)) = part.split_once('=') else { continue };
        let (name, rest) = (name.trim(), rest.trim_start());
        if name != ":D"
            && !found.iter().any(|(known, _)| *known == name)
            && let Some(quote) = rest.chars().next().filter(|character| *character == '"' || *character == '\'')
            && let Some(end) = rest[1..].find(quote)
        {
            found.push((name, &rest[..end + 2]));
        }
    }
    found
}

/// What stands inside each outermost `prop` element of `body`.
fn prop_contents(body: &str) -> Result<String> {
    let mut props = String::new();
    let mut rest = body;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        let Some((inside, after)) = rest.split_once('>') else { break };
        rest = after;
        let tag = inside.split_whitespace().next().unwrap_or("");
        if tag.starts_with('/') || tag.rsplit(':').next() != Some("prop") {
            continue;
        }
        // An element that never closes holds all that follows.
        let Some((content, after)) = rest.split_once(format!("</{tag}>").as_str()) else { break };
        if props.len() + content.len() > MAX_XML_BYTES {
            return Err(Failure::PropertyTooLarge.into());
        }
        props.push_str(content);
        rest = after;
    }
    Ok(props)
}

/// Accepts every property and stores none.
#[inline(never)]
#[optimize(size)]
pub(crate) fn proppatch(
    runtime: &Runtime,
    _: &Request,
    connection: &mut Connection,
    path: &str,
) -> Result<Reply<'static>> {
    entry_at(runtime, path)?;
    let body = connection.body_text(MAX_XML_BYTES + 1)?;
    if body.len() > MAX_XML_BYTES {
        return Err(Failure::PropertyTooLarge.into());
    }
    let declared = namespaces(&body);
    let namespaces = fmt::from_fn(|formatter| {
        declared.iter().try_for_each(|(name, value)| write!(formatter, " xmlns{name}={value}"))
    });
    let props = prop_contents(&body)?;
    let response = format!(
        "<D:multistatus xmlns:D=\"DAV:\"><D:response><D:href>{}</D:href><D:propstat><D:prop{namespaces}>{props}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response></D:multistatus>",
        xml(paths::href(path, false))
    );
    Ok(Reply::new(Status::MULTI_STATUS).header("Content-Type", XML_TYPE).text(response))
}

/// Grants every lock and holds none.
#[inline(never)]
#[optimize(size)]
pub(crate) fn lock(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    path: &str,
) -> Result<Reply<'static>> {
    let exists = metadata(runtime.fs.as_ref(), path)?.is_some();
    if !exists {
        parent_exists(runtime.fs.as_ref(), path)?;
    }
    let body = connection.body_text(MAX_XML_BYTES)?;
    if !exists && !paths::is_junk(path) {
        runtime.fs.create(path, Some(0))?.finish()?;
    }
    let refresh = request
        .header("if")
        .and_then(|value| value.split('<').nth(1))
        .and_then(|value| value.split('>').next())
        .filter(|candidate| body.trim().is_empty() && candidate.starts_with("opaquelocktoken:"));
    let token = if let Some(refreshed) = refresh {
        refreshed.to_string()
    } else {
        let mut random = [0; 16];
        runtime.system.random(&mut random);
        format!("opaquelocktoken:{:032x}", u128::from_ne_bytes(random))
    };
    let scope = if body.contains("shared") { "shared" } else { "exclusive" };
    let depth = if request.header("depth") == Some("0") { "0" } else { "infinity" };
    let body = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?><D:prop xmlns:D=\"DAV:\"><D:lockdiscovery><D:activelock><D:locktype><D:write/></D:locktype><D:lockscope><D:{scope}/></D:lockscope><D:depth>{depth}</D:depth><D:timeout>Second-{LOCK_SECS}</D:timeout><D:locktoken><D:href>{}</D:href></D:locktoken><D:lockroot><D:href>{}</D:href></D:lockroot></D:activelock></D:lockdiscovery></D:prop>",
        xml(&token),
        xml(paths::href(path, false))
    );
    let reply = Reply::new(if exists { Status::OK } else { Status::CREATED }).header("Content-Type", XML_TYPE);
    Ok(reply.header("Lock-Token", format!("<{token}>")).text(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_prop_elements_are_answered_once() {
        let nested = format!("{}</prop>", "<prop>".repeat((MAX_XML_BYTES - "</prop>".len()) / "<prop>".len()));
        let kept = prop_contents(&nested).unwrap().len();
        assert!(kept < MAX_XML_BYTES, "{kept} bytes kept of {}", nested.len());
        let two = "<D:set><D:prop><a/></D:prop></D:set><D:remove><D:prop><b/></D:prop></D:remove>";
        assert_eq!(prop_contents(two).unwrap(), "<a/><b/>");
        assert_eq!(prop_contents("<D:prop><a/>").unwrap(), "", "never closed");
    }

    #[test]
    fn properties_past_the_cap_are_refused() {
        let body = format!("<prop>{}</prop>", "x".repeat(MAX_XML_BYTES + 1));
        assert_eq!(prop_contents(&body).map_err(|fault| fault.failure), Err(Failure::PropertyTooLarge));
    }
}
