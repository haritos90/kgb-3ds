//! Downloads, whole or by range.

use std::io::Write;

use crate::ctx::Runtime;
use crate::failure::{Failure, Result};
use crate::http::{Connection, Reply, Request, Status, Validators, etag, media};
use crate::paths;
use crate::pump::{self, Reader};
use crate::state::Note;
use crate::state::{Job, Kind, LARGE_TRANSFER_BYTES, State, Subject};

use super::ended;
use crate::time::http_date;

/// Bytes a file name keeps in a header.
const FILENAME_SAFE: &[u8] = b"!#$&+-.^_`|~";
/// Types a browser runs scripts in.
const ACTIVE_EXTENSIONS: [&str; 4] = ["html", "htm", "svg", "xml"];
/// Opens those apart from this server: no scripts, no requests.
const SANDBOX_POLICY: &str = "sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:";

/// The `Content-Disposition` that saves a body as `name`.
pub(crate) fn attachment(name: &str) -> String {
    format!("attachment; filename*=UTF-8''{}", paths::percent_encode(name, FILENAME_SAFE))
}

/// The bytes a `Range` header asks for, both ends included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteRange {
    pub first: u64,
    pub last: u64,
}

pub(crate) fn get<'a>(
    runtime: &'a Runtime,
    request: &'a Request,
    connection: &mut Connection,
    path: &'a str,
) -> Result<Reply<'a>> {
    let entry = runtime.fs.stat(path)?;
    if entry.is_folder {
        if !request.accepts(media::HTML_MEDIA) {
            return crate::vfs::listing(runtime, path, &entry);
        }
        if !runtime.state.settings().has_web_page {
            return Err(Failure::WebDisabled.into());
        }
        return crate::web::INDEX.serve(request);
    }
    // Opened first: unreadable files get no conditional or range answer.
    let file = runtime.fs.open(path)?;
    let modified = entry.mtime.map(|time| http_date(time).to_string());
    let tag = etag(&entry).map(|tag| tag.to_string());
    let known = Validators { tag: tag.as_deref(), modified: modified.as_deref() };
    let (is_unchanged, asked) = (
        request.is_unchanged(known),
        match request.header("range") {
            Some(raw) if request.is_range_current(known) => range(raw, entry.size),
            _ => Asked::Whole,
        },
    );
    let is_active = paths::has_extension(path, &ACTIVE_EXTENSIONS);
    let fields = [("Content-Type", media::of_file(path)), ("Accept-Ranges", "bytes"), ("Cache-Control", "no-cache")];
    let file_fields = |reply: Reply<'a>| {
        reply
            .with(fields)
            .with(is_active.then_some(("Content-Security-Policy", SANDBOX_POLICY)))
            .with(modified.map(|date| ("Last-Modified", date)))
            .with(tag.map(|tag| ("ETag", tag)))
    };
    if is_unchanged {
        return Ok(file_fields(Reply::new(Status::NOT_MODIFIED)));
    }
    let disposition = request.flag("dl").then(|| attachment(paths::name(path)));
    let (status, offset, length) = match asked {
        Asked::Part(ByteRange { first, last }) => (Status::PARTIAL_CONTENT, first, last - first + 1),
        Asked::Unsatisfiable | Asked::Whole => (Status::OK, 0, entry.size),
    };
    let content_range = match asked {
        Asked::Part(ByteRange { first, last }) => Some(format!("bytes {first}-{last}/{}", entry.size)),
        Asked::Unsatisfiable => Some(format!("bytes */{}", entry.size)),
        Asked::Whole => None,
    };
    let reply = match asked {
        Asked::Unsatisfiable => Reply::refusal(Failure::RangeNotSatisfiable),
        Asked::Part(_) | Asked::Whole => Reply::new(status),
    };
    let reply = file_fields(reply)
        .with(disposition.map(|value| ("Content-Disposition", value)))
        .with(content_range.map(|range| ("Content-Range", range)));
    if asked == Asked::Unsatisfiable {
        return Ok(reply);
    }
    let (peer, is_listed) = (connection.peer, request.is_listed(runtime.state.settings().is_debug));
    Ok(reply.stream(Some(length), move |out| {
        out.flush()?;
        let begin = if is_listed { State::begin_from } else { State::begin_unlisted };
        let active = begin(&runtime.state, peer, Job::new(Kind::Download, Subject::Path(path.into())), length, 0);
        let reader = Reader { file, offset, remaining: length };
        let sent = pump::download(runtime.system.as_ref(), &runtime.state, &active.transfer, reader, out);
        if sent.is_ok() && length > LARGE_TRANSFER_BYTES {
            runtime.state.log(Note::file_downloaded(path, active.transfer.figures()));
        }
        let result = sent.as_ref().map_err(|error| ended(error, &active.transfer));
        active.close(&result);
        result.copied()
    }))
}

/// What a `Range` header asks of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// No range, or one the server does not honour.
    Whole,
    Part(ByteRange),
    /// A range that starts past the end.
    Unsatisfiable,
}

/// The single byte range `raw` asks of `size` bytes.
pub fn range(raw: &str, size: u64) -> Asked {
    let Some((first, last)) = raw.strip_prefix("bytes=").and_then(|spec| spec.split_once('-')) else {
        return Asked::Whole;
    };
    let number = |text: &str| text.parse::<u64>().ok();
    let (first, last) = match (first, last) {
        ("", suffix) => match number(suffix) {
            Some(0) => return Asked::Unsatisfiable,
            Some(suffix) => (size.saturating_sub(suffix), size.saturating_sub(1)),
            None => return Asked::Whole,
        },
        (first, "") => match number(first) {
            Some(first) => (first, size.saturating_sub(1)),
            None => return Asked::Whole,
        },
        (first, last) => match (number(first), number(last)) {
            (Some(first), Some(last)) if first <= last => (first, last.min(size.saturating_sub(1))),
            _ => return Asked::Whole,
        },
    };
    if first >= size { Asked::Unsatisfiable } else { Asked::Part(ByteRange { first, last }) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranges() {
        assert_eq!(range("bytes=2-99", 10), Asked::Part(ByteRange { first: 2, last: 9 }));
        assert_eq!(range("bytes=-3", 10), Asked::Part(ByteRange { first: 7, last: 9 }));
        assert_eq!(range("bytes=10-", 10), Asked::Unsatisfiable);
        assert_eq!(range("bytes=-0", 10), Asked::Unsatisfiable);
        assert_eq!(range("bytes=0-", 0), Asked::Unsatisfiable);
    }

    #[test]
    fn ranges_the_server_does_not_honour_give_the_whole_file() {
        for raw in ["bytes=0-1,3-4", "items=0-1", "bytes=x-2", "bytes=5-2", "bytes=3", "bytes=-"] {
            assert_eq!(range(raw, 10), Asked::Whole, "{raw}");
        }
    }
}
