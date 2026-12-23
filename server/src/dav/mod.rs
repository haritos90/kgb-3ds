//! WebDAV methods over the served storages.

use std::io;

use crate::card::{self, metadata, parent_exists};
use crate::ctx::Runtime;
use crate::failure::{Failure, Fault, Result};
use crate::files::{self, Arrival, Replacing};
use crate::http::{Connection, Method, Reply, Request, Status};
use crate::paths;
use crate::state::{Active, Kind, Note, Transfer};
use crate::undo::{self, Item};
use crate::upload::{self, Put, put};
use crate::vfs;

mod get;
mod props;

/// Names the undo entry of what a request replaced.
const UNDO_HEADER: &str = "x-undo";

pub(crate) use get::{attachment, get};
pub(crate) use props::{lock, propfind, proppatch};

/// `reply`, naming the undo entry when there is one.
fn undone(reply: Reply<'static>, undo: Option<u32>) -> Reply<'static> {
    match undo {
        Some(id) => reply.header(UNDO_HEADER, id.to_string()),
        None => reply,
    }
}

pub fn decode_path(raw: &str) -> Result<String> {
    paths::decode(raw, false).and_then(|decoded| paths::normalize(&decoded)).ok_or_else(|| Failure::InvalidPath.into())
}
pub fn destination(request: &Request) -> Result<String> {
    let value = request.header("destination").ok_or(Failure::MissingDestination)?;
    let raw = if let Some((scheme, rest)) = value.split_once("://") {
        if !matches!(scheme, "http" | "https") {
            return Err(Failure::InvalidDestination.into());
        }
        let (authority, path) = rest.find('/').map_or((rest, "/"), |i| rest.split_at(i));
        if request.header("host").is_some_and(|host| !host.eq_ignore_ascii_case(authority)) {
            return Err(Failure::OtherServer.into());
        }
        path
    } else {
        value
    };
    if !raw.starts_with('/') {
        return Err(Failure::InvalidDestination.into());
    }
    decode_path(raw.split('?').next().unwrap_or(raw))
}

/// Tells a client which methods a path takes.
pub(crate) fn options(allow: String) -> Reply<'static> {
    Reply::new(Status::OK).header("DAV", "1, 2").header("MS-Author-Via", "DAV").header("Allow", allow)
}

pub(crate) fn store(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    path: &str,
) -> Result<Reply<'static>> {
    if paths::is_junk(path) {
        return Ok(Reply::new(Status::CREATED));
    }
    Ok(match put(runtime, request, connection, path, request.is_listed(runtime.state.settings().is_debug))? {
        Put::Done { has_replaced: replaced, undo } => {
            undone(Reply::new(if replaced { Status::NO_CONTENT } else { Status::CREATED }), undo)
        }
        Put::Partial { received, token } => {
            Reply::json(Status::ACCEPTED, upload::received(received)).header(upload::UPLOAD_HEADER, token)
        }
    })
}

/// Starts `kind` on `path`; unlisted and Mac metadata stay out.
fn begin(runtime: &Runtime, request: &Request, connection: &Connection, kind: Kind, path: &str) -> Active {
    let is_listed = request.is_listed(runtime.state.settings().is_debug) && !paths::is_junk(path);
    files::begin_for(&runtime.state, connection.peer, kind, path, is_listed)
}

pub(crate) fn delete(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    path: &str,
) -> Result<Reply<'static>> {
    if path == "/" {
        return Err(Failure::RootProtected.into());
    }
    runtime.fs.stat(path)?;
    if runtime.state.is_uploading_within(path) {
        return Err(Failure::UploadRunning.into());
    }
    let active = begin(runtime, request, connection, Kind::Delete, path);
    let card = Some(runtime.card.as_ref());
    let deleted = files::delete(runtime.fs.as_ref(), card, &runtime.state, path, &active.transfer)
        .map_err(|error| ended(&error, &active.transfer));
    let undo = active.transfer.undo();
    active.close(&deleted);
    deleted?;
    runtime.state.log(Note::dav_deleted(path));
    Ok(undone(Reply::new(Status::NO_CONTENT), undo))
}

pub(crate) fn make_dir(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    path: &str,
) -> Result<Reply<'static>> {
    if metadata(runtime.fs.as_ref(), path)?.is_some() {
        return Err(Failure::CollectionExists.into());
    }
    parent_exists(runtime.fs.as_ref(), path)?;
    if request.has_body() {
        return Err(Failure::CollectionBody.into());
    }
    let active = begin(runtime, request, connection, Kind::NewFolder, path);
    let made = runtime.fs.mkdir(path).map_err(Fault::from);
    active.close(&made);
    made?;
    runtime.state.log(Note::dav_folder_made(path));
    Ok(Reply::new(Status::CREATED))
}

/// Copies or moves on the card.
pub(crate) fn transfer(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    path: &str,
) -> Result<Reply<'static>> {
    let to = destination(request)?;
    vfs::refuse_change(runtime, &to)?;
    let source = runtime.fs.stat(path)?;
    let is_move = request.method == Method::Move;
    // The same name in another case: a rename only.
    let is_respelled = paths::is_same(path, &to);
    let is_nested = paths::is_inside(path, &to) || paths::is_inside(&to, path);
    if path == "/" || to == "/" || path == to || is_nested || (is_respelled && !is_move) {
        return Err(Failure::DestinationRefused.into());
    }
    // Refuse copying held uploads or active part files.
    if !is_move && runtime.state.has_part_within(path) {
        return Err(Failure::UploadRunning.into());
    }
    // Hold the destination, and the source on a move.
    let _to_claim = runtime.state.claim(&to, None, false).ok_or(Failure::UploadRunning)?;
    let _from_claim = if is_move && !is_respelled {
        Some(runtime.state.claim(path, None, false).ok_or(Failure::UploadRunning)?)
    } else {
        None
    };
    parent_exists(runtime.fs.as_ref(), &to)?;
    let exists = !is_respelled && metadata(runtime.fs.as_ref(), &to)?.is_some();
    if exists && request.forbids_overwrite() {
        return Err(Failure::DestinationExists.into());
    }
    let kind = match (is_move, paths::is_same(paths::parent(path), paths::parent(&to))) {
        (true, true) => Kind::Rename,
        (true, false) => Kind::Move,
        (false, _) => Kind::Copy,
    };
    let active = begin(runtime, request, connection, kind, path);
    let landing = match (is_respelled, is_move, source.is_folder && request.header("depth") == Some("0")) {
        (true, ..) => Landing::Respell,
        (false, true, _) => Landing::Move,
        (false, false, true) => Landing::EmptyFolder,
        (false, false, false) => Landing::Copy,
    };
    let placed =
        place(runtime, &active.transfer, [path, &to], exists, landing).map_err(|error| ended(&error, &active.transfer));
    if placed.is_ok() && is_move {
        active.transfer.record_move(path, &to);
    }
    let undo = active.transfer.undo();
    active.close(&placed);
    placed?;
    runtime.state.log(if is_move { Note::dav_moved(path, &to) } else { Note::dav_copied(path, &to) });
    Ok(undone(Reply::new(if exists { Status::NO_CONTENT } else { Status::CREATED }), undo))
}

/// How a COPY or MOVE lands.
#[derive(Clone, Copy)]
enum Landing {
    /// On its own name in another case.
    Respell,
    Move,
    /// A folder copied without its contents.
    EmptyFolder,
    Copy,
}

/// Lands `from` on `to`; the old goes to undo.
fn place(
    runtime: &Runtime,
    transfer: &Transfer,
    [from, to]: [&str; 2],
    replaces: bool,
    landing: Landing,
) -> io::Result<()> {
    let fs = runtime.fs.as_ref();
    let at = Replacing { fs, card: Some(runtime.card.as_ref()), state: &runtime.state, transfer, moved_from: None };
    match landing {
        Landing::Respell => {
            let dir = fs.stat(from)?.is_folder;
            card::respell(fs, from, to, |spare| runtime.state.log(Note::respell_via(from, spare)))?;
            files::note(&at, vec![Item::moved(from, to, dir)]);
            Ok(())
        }
        Landing::Move => files::replace(&Replacing { moved_from: Some(from), ..at }, to, Arrival::Renamed(from)),
        Landing::EmptyFolder => files::replace(&at, to, Arrival::Folder),
        Landing::Copy => {
            let weight = files::weigh_all(fs, &runtime.state, [&from.to_string()].into_iter(), transfer);
            transfer.set_total(weight.bytes);
            files::clear_spare(fs, to)?;
            if undo::make_room(runtime.card.as_ref(), &runtime.state, weight.bytes)
                .is_ok_and(|free| free < weight.bytes)
            {
                return Err(Failure::StorageFull.io(io::ErrorKind::StorageFull));
            }
            let copies = runtime.state.copies_in(runtime.card.as_ref(), paths::parent(to));
            let copied = if replaces {
                files::copy_over(&at, from, to, &mut 0)
            } else {
                files::copy(fs, from, to, Some(transfer))
            };
            copies.end(copied.is_ok());
            copied
        }
    }
}

/// A job's failure; a cancel reads as one.
pub(crate) fn ended(error: &io::Error, transfer: &Transfer) -> Fault {
    if transfer.is_cancelled() { Failure::Cancelled.into() } else { error.into() }
}

#[expect(clippy::unnecessary_wraps, reason = "every route handler shares one signature")]
pub(crate) fn unlock(_: &Runtime, _: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    Ok(Reply::new(Status::NO_CONTENT))
}
