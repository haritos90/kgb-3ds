//! Uploads to the card: whole, ranged and resumed.

use std::io::{self, Read};
use std::net::IpAddr;
use std::sync::Arc;

use crate::bytes;
use crate::card::{self, FAT_FILE_MAX_BYTES, Wrap, metadata, parent_exists};
use crate::ctx::Runtime;
use crate::failure::{Failure, Fault, Result};
use crate::files::{self, Arrival, Replacing};
use crate::http::etag;
use crate::http::{Connection, Method, Reply, Request, Status};
use crate::json::Object;
use crate::platform::{Entry, FileWrite, System};
use crate::pump::{self, Sink, Source};
use crate::state::Note;
use crate::state::{Claimed, Job, JobEnd, Kind, State, Subject, Transfer, UploadAsk, UploadTag};
use crate::undo::Room;

/// Identifies one resumable upload across its ranges.
pub const UPLOAD_HEADER: &str = concat!("x-", lang::app_id!(), "-upload");
/// Longest `X-KGB-Upload` token accepted, in bytes.
const MAX_TOKEN_BYTES: usize = 64;
/// Random bytes in a server-issued upload token.
const ISSUED_TOKEN_BYTES: usize = 16;

/// Byte range of one resumable upload request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: u64,
    pub end: u64,
    pub total: u64,
}
impl Span {
    pub fn is_last(&self) -> bool {
        self.end + 1 == self.total
    }
}
/// Parses `Content-Range: bytes S-E/T` on an upload.
pub fn span(request: &Request) -> Result<Option<Span>> {
    let Some(value) = request.header("content-range") else { return Ok(None) };
    let bad = || Fault::from(Failure::InvalidContentRange);
    let (range, total) = value.strip_prefix("bytes ").and_then(|rest| rest.split_once('/')).ok_or_else(bad)?;
    let (first, last) = range.split_once('-').ok_or_else(bad)?;
    let num = |text: &str| text.trim().parse::<u64>().map_err(|_| bad());
    let span = Span { start: num(first)?, end: num(last)?, total: num(total)? };
    if span.start > span.end || span.end >= span.total || request.length != Some(span.end - span.start + 1) {
        return Err(bad());
    }
    Ok(Some(span))
}
/// Parses `X-KGB-Upload` when sent; refuses duplicates or bad tokens.
pub(crate) fn token(request: &Request) -> Result<Option<&str>> {
    let mut values = request.headers(UPLOAD_HEADER);
    let Some(value) = values.next() else { return Ok(None) };
    let is_token = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.');
    if values.next().is_some() || value.is_empty() || value.len() > MAX_TOKEN_BYTES || !value.bytes().all(is_token) {
        return Err(Failure::InvalidHeader.into());
    }
    Ok(Some(value))
}
/// Fresh random token for a headerless ranged upload.
pub(crate) fn issue_token(system: &dyn System) -> String {
    let mut raw = [0u8; ISSUED_TOKEN_BYTES];
    system.random(&mut raw);
    bytes::hex(&raw)
}
/// Removes the claimed path's part file, logging a failure.
fn drop_part(runtime: &Runtime, claimed: &Claimed, part: &str) {
    let dropped = claimed.claim.drop_part(runtime.fs.as_ref(), runtime.card.as_ref(), part);
    runtime.state.log_err(dropped, |cause| Note::remove_failed(part, cause));
}
/// Removes the expired part files that `claimed` took over.
pub(crate) fn reap_parts(runtime: &Runtime, claimed: &Claimed) {
    claimed.expired_files.iter().for_each(|file| drop_part(runtime, claimed, file));
}
pub(crate) fn refuse_if_closing(runtime: &Runtime) -> Result<()> {
    if runtime.state.is_closing() {
        return Err(Failure::Closing.into());
    }
    Ok(())
}
/// What a resumable upload holds, as the client is told.
pub(crate) fn received(bytes: u64) -> Object {
    Object::new().number("received", bytes)
}
pub fn part_path(path: &str) -> String {
    Wrap::Upload.around(path)
}
pub enum Put {
    /// Stored whole, replacing or not, with its undo entry.
    Done {
        has_replaced: bool,
        undo: Option<u32>,
    },
    Partial {
        received: u64,
        token: String,
    },
}

/// Where one upload goes.
struct Incoming<'a> {
    path: &'a str,
    part: &'a str,
    span: Option<Span>,
    /// The whole size, when the client gave it.
    total: Option<u64>,
    replaces: bool,
    /// The client forbade replacing a file.
    is_new_only: bool,
    /// The job list shows how it ends.
    is_listed: bool,
}

/// A failed upload, and whether its part file stays.
struct Failed {
    error: Fault,
    keeps: bool,
}

/// What an incoming file replaces, and its size.
struct Admitted {
    span: Option<Span>,
    old: Option<Entry>,
    is_new_only: bool,
    total: Option<u64>,
}

/// Checks a body may come before it is read.
#[optimize(size)]
fn admit(runtime: &Runtime, request: &Request, path: &str) -> Result<Admitted> {
    refuse_if_closing(runtime)?;
    let span = span(request)?;
    parent_exists(runtime.fs.as_ref(), path)?;
    let old = metadata(runtime.fs.as_ref(), path)?;
    if old.as_ref().is_some_and(|entry| entry.is_folder) {
        return Err(Failure::DestinationIsFolder.into());
    }
    // Too long for its spares: refused before anything is written.
    card::spares_fit(runtime.fs.as_ref(), path, &part_path(path), old.is_some())?;
    let is_new_only = request.forbids_replacing();
    if is_new_only && old.is_some() {
        return Err(Failure::DestinationExists.into());
    }
    let tag = old.as_ref().and_then(etag).map(|tag| tag.to_string());
    if let Some(refused) = request.write_refusal(old.is_some(), tag.as_deref()) {
        return Err(Fault::from(refused));
    }
    let total = span.map(|span| span.total).or(request.length);
    if total.is_some_and(|n| n > FAT_FILE_MAX_BYTES) {
        return Err(Failure::FatLimit.into());
    }
    Ok(Admitted { span, old, is_new_only, total })
}

/// Takes a file in; listed, even refused, when `is_listed`.
#[optimize(size)]
pub(crate) fn put(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    path: &str,
    is_listed: bool,
) -> Result<Put> {
    let peer = connection.peer;
    let refused = |fault: Fault| {
        if is_listed && !runtime.state.holds(path) {
            let is_file = matches!(metadata(runtime.fs.as_ref(), path), Ok(Some(entry)) if !entry.is_folder);
            let job = Job::new(if is_file { Kind::Replace } else { Kind::Upload }, Subject::Path(path.into()));
            runtime.state.begin_from(peer, job, 0, 0).end(JobEnd::Failed(fault.clone()));
        }
        fault
    };
    let token = token(request).map_err(refused)?;
    let Admitted { span, old, is_new_only, total } = admit(runtime, request, path).map_err(refused)?;
    let ask = match span {
        Some(span) if span.start > 0 => UploadAsk::Resume { peer, total: span.total, token },
        _ => UploadAsk::Start { peer, token, is_ranged: span.is_some() },
    };
    // The upload holding the path is listed already.
    let claimed = runtime
        .state
        .claim_upload(path, Some(connection.stream.clone()), ask, || issue_token(runtime.system.as_ref()))?;
    reap_parts(runtime, &claimed);
    let part = part_path(path);
    let replaces = old.is_some();
    let target = Incoming { path, part: &part, span, total, replaces, is_new_only, is_listed };
    receive(runtime, connection, &target, &claimed).map_err(|failed| {
        if !failed.keeps {
            drop_part(runtime, &claimed, &part);
        }
        if failed.error.is_cancelled() {
            runtime.state.log(Note::upload_cancelled(path));
        }
        failed.error
    })
}
/// Takes the body into the part file and places it.
#[optimize(size)]
fn receive(
    runtime: &Runtime,
    connection: &mut Connection,
    to: &Incoming,
    claimed: &Claimed,
) -> std::result::Result<Put, Failed> {
    let (peer, start) = (connection.peer, to.span.map_or(0, |span| span.start));
    // A resumed range keeps what it had before this request.
    let kept = |error: Fault| Failed { error, keeps: start > 0 };
    let kind = if to.replaces { Kind::Replace } else { Kind::Upload };
    let job = Job::new(kind, Subject::Path(to.path.into()));
    let total = to.total.unwrap_or(0);
    let resumed = if to.is_listed { runtime.state.resume_held(&job, claimed.lease, peer, total, start) } else { None };
    if claimed.is_restart && resumed.is_none() && to.is_listed {
        runtime.state.end_held(|held| held.path() == Some(to.path), &JobEnd::Cancelled);
    }
    let had_held = resumed.is_some();
    let begin = if to.is_listed { State::begin_from } else { State::begin_unlisted };
    let mut active = resumed.unwrap_or_else(|| begin(&runtime.state, peer, job, total, start));
    // One that begins again leaves its old bytes.
    if start == 0 && claimed.is_restart {
        drop_part(runtime, claimed, to.part);
    }
    let coming = total.saturating_sub(start);
    let opened = Room::admit(&runtime.card, &runtime.state, coming, Failure::SdFull)
        .and_then(|room| Ok((open_part(runtime, to, &room, claimed, [start, coming])?, room.most())));
    let (file, most) = match opened {
        Ok(opened) => opened,
        // A failed resume waits for one that can go on.
        Err(error) if start > 0 => {
            if had_held {
                active.hold();
            } else {
                active.end(JobEnd::Failed(error.clone()));
            }
            return Err(kept(error));
        }
        Err(error) => {
            claimed.claim.release_part();
            active.end(JobEnd::Failed(error.clone()));
            return Err(kept(error));
        }
    };
    let mut limited = Limited::for_card(connection, to.total.is_none().then_some(most), start);
    let (result, sink) = pump::upload(
        runtime.system.as_ref(),
        Some(runtime.state.as_ref()),
        &active.transfer,
        &mut limited,
        Sink::File(file),
    );
    let placed = match finish(result, sink, &active.transfer, to.span) {
        End::Whole => {
            let outcome = place(runtime, to, &active.transfer)
                .map(|()| claimed.claim.unlist_part(runtime.card.as_ref()))
                .map_err(|error| Failed { error, keeps: false });
            claimed.claim.release_part();
            outcome
        }
        End::Part(next) => {
            let token = if let Some(tag) = &claimed.tag {
                let lease = claimed.claim.hold_part(total, peer, tag.clone(), Some(to.part.into()));
                active.bind_lease(lease);
                tag.as_str().into()
            } else {
                String::new()
            };
            active.hold();
            return Ok(Put::Partial { received: next, token });
        }
        // Only a paused body with bytes stays to resume.
        End::Broken(error) if error.is_paused() && active.transfer.done() > 0 => {
            if let Some(tag) = &claimed.tag {
                let lease = claimed.claim.hold_part(total, peer, tag.clone(), Some(to.part.into()));
                active.bind_lease(lease);
            }
            Err(Failed { error, keeps: true })
        }
        End::Broken(error) => {
            claimed.claim.release_part();
            let error = if error.is_paused() { Failure::UploadInterrupted.into() } else { error };
            Err(Failed { keeps: false, error })
        }
        End::Unsaved(error) => {
            claimed.claim.release_part();
            Err(Failed { error, keeps: false })
        }
    };
    let undo = active.transfer.undo();
    active.close(&placed.as_ref().map_err(|failed| failed.error.clone()));
    placed.map(|()| Put::Done { has_replaced: to.replaces, undo })
}
/// Starts the part file, or reopens it for a resume.
#[optimize(size)]
fn open_part(
    runtime: &Runtime,
    to: &Incoming,
    room: &Arc<Room<'static>>,
    claimed: &Claimed,
    [start, coming]: [u64; 2],
) -> Result<Box<dyn FileWrite>> {
    let fs = runtime.fs.as_ref();
    if start == 0 {
        claimed.claim.list_part(runtime.card.as_ref());
    } else if !metadata(fs, to.part)?.is_some_and(|entry| !entry.is_folder && entry.size == start) {
        return Err(Failure::ResumeMismatch.into());
    }
    Ok(room.file(fs, to.part, start, coming)?)
}
/// Moves the finished part file over its target.
fn place(runtime: &Runtime, to: &Incoming, transfer: &Transfer) -> Result<()> {
    if to.is_new_only {
        runtime.fs.rename(to.part, to.path).map_err(|error| match error.kind() {
            io::ErrorKind::AlreadyExists => Fault::from(Failure::DestinationExists),
            _ => error.into(),
        })?;
    } else {
        let at = Replacing {
            fs: runtime.fs.as_ref(),
            card: Some(runtime.card.as_ref()),
            state: &runtime.state,
            transfer,
            moved_from: None,
        };
        files::replace(&at, to.path, Arrival::Renamed(to.part))?;
    }
    runtime.state.log(Note::file_uploaded(to.path, transfer.figures()));
    Ok(())
}
/// The whole file's size, as a question names it.
pub(crate) fn asked_size(request: &Request) -> Option<u64> {
    request.query("size").and_then(|text| text.parse().ok())
}
/// Answers how many bytes are held, and for which upload.
#[optimize(size)]
pub(crate) fn told(state: &State, tag: Option<UploadTag>, held: u64) -> Reply<'static> {
    // So nobody sends a body only to have it refused.
    let is_refused = state.is_keyboard_open();
    let body = received(held);
    let reply = Reply::json(Status::OK, if is_refused { body.bool("keyboard_open", true) } else { body });
    match tag.filter(|_| held > 0) {
        Some(tag) => reply.header(UPLOAD_HEADER, tag.as_str().to_string()),
        None => reply,
    }
}
/// Bytes held for a paused upload; changes nothing.
#[optimize(size)]
pub(crate) fn tell(
    runtime: &Runtime,
    request: &Request,
    peer: IpAddr,
    key: &str,
    held: &dyn Fn() -> io::Result<u64>,
) -> Result<Reply<'static>> {
    let tag = runtime.state.paused_tag(key, peer, token(request)?, asked_size(request))?;
    let held = if tag.is_some() { held()? } else { 0 };
    Ok(told(&runtime.state, tag, held))
}
/// The size of the part file at `part`, if there.
pub(crate) fn part_size(runtime: &Runtime, part: &str) -> io::Result<Option<u64>> {
    Ok(metadata(runtime.fs.as_ref(), part)?.filter(|entry| !entry.is_folder).map(|entry| entry.size))
}
/// Tells the bytes held; a `POST` ends a stalled upload.
#[optimize(size)]
pub(crate) fn part(runtime: &Runtime, request: &Request, peer: IpAddr, path: &str) -> Result<Reply<'static>> {
    let part = part_path(path);
    let held = || Ok(part_size(runtime, &part)?.unwrap_or(0));
    if request.method == Method::Get {
        return tell(runtime, request, peer, path, &held);
    }
    let (token, size) = (token(request)?, asked_size(request));
    let ask = if request.method == Method::Delete {
        UploadAsk::Delete { peer, token }
    } else {
        UploadAsk::Probe { peer, token, size }
    };
    let claimed = runtime.state.claim_upload(path, None, ask, || issue_token(runtime.system.as_ref()))?;
    reap_parts(runtime, &claimed);
    if request.method == Method::Delete {
        if token.is_none() || claimed.has_held {
            runtime.state.end_held(|job| job.path() == Some(path), &JobEnd::Cancelled);
            // A file that no upload holds may be anyone's.
            if claimed.has_held {
                claimed.claim.drop_part(runtime.fs.as_ref(), runtime.card.as_ref(), &part)?;
            }
            claimed.claim.release_part();
        }
        return Ok(Reply::new(Status::NO_CONTENT));
    }
    if !claimed.has_held {
        return Ok(told(&runtime.state, None, 0));
    }
    let held = held()?;
    if held == 0 {
        runtime.state.end_held(|job| job.path() == Some(path), &JobEnd::Cancelled);
        drop_part(runtime, &claimed, &part);
        claimed.claim.release_part();
    }
    Ok(told(&runtime.state, claimed.tag, held))
}
/// How the body of one upload request ended.
pub(crate) enum End {
    /// Every byte arrived and the sink is closed.
    Whole,
    /// The range arrived; the next one starts here.
    Part(u64),
    /// Cancelled, dropped or failed on the way in.
    Broken(Fault),
    /// All in, but closing the sink failed.
    Unsaved(Fault),
}
/// Closes the sink after the pump, or cancels it.
#[optimize(size)]
pub(crate) fn finish(result: io::Result<u64>, sink: Sink, transfer: &Transfer, span: Option<Span>) -> End {
    if transfer.is_cancelled() {
        sink.cancel();
        return End::Broken(Failure::Cancelled.into());
    }
    if let Err(error) = result {
        sink.cancel();
        return End::Broken(if span.is_some() && pump::is_dropped(&error) {
            Failure::Paused.into()
        } else {
            error.into()
        });
    }
    if let Err(error) = sink.finish() {
        return End::Unsaved(error.into());
    }
    match span {
        Some(span) if !span.is_last() => End::Part(span.end + 1),
        _ => End::Whole,
    }
}
/// A body that ends where the card does.
pub(crate) struct Limited<'a> {
    reader: &'a mut dyn Source,
    remaining: u64,
    /// What a longer body is reported as.
    full: Limit,
}

/// What caps a body.
#[derive(Clone, Copy)]
enum Limit {
    Space,
    FatFile,
}

impl Limit {
    fn error(self) -> io::Error {
        match self {
            Limit::Space => Failure::StorageFull.io(io::ErrorKind::StorageFull),
            Limit::FatFile => Failure::TooLarge.io(io::ErrorKind::FileTooLarge),
        }
    }
}
impl<'a> Limited<'a> {
    /// Stops at the FAT limit, or after `most` bytes.
    #[optimize(size)]
    pub fn for_card(reader: &'a mut dyn Source, most: Option<u64>, held: u64) -> Self {
        let (file, most) = (FAT_FILE_MAX_BYTES.saturating_sub(held), most.unwrap_or(u64::MAX));
        let full = if most < file { Limit::Space } else { Limit::FatFile };
        Limited { reader, remaining: file.min(most), full }
    }
    fn limit(&self, bytes: &[u8]) -> usize {
        bytes.len().min(usize::try_from(self.remaining.saturating_add(1)).unwrap_or(usize::MAX))
    }
    fn count(&mut self, n: usize) -> io::Result<usize> {
        if n as u64 > self.remaining {
            return Err(self.full.error());
        }
        self.remaining -= n as u64;
        Ok(n)
    }
}
impl Read for Limited<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let limit = self.limit(bytes);
        let n = self.reader.read(&mut bytes[..limit])?;
        self.count(n)
    }
}
impl Source for Limited<'_> {
    fn read_now(&mut self, bytes: &mut [u8]) -> io::Result<Option<usize>> {
        let limit = self.limit(bytes);
        match self.reader.read_now(&mut bytes[..limit])? {
            Some(n) => self.count(n).map(Some),
            None => Ok(None),
        }
    }
}
