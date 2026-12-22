//! Folder listings, checksums and held upload parts.

use std::io;

use lang::{Label, Language};

use super::query_path;
use crate::ctx::Runtime;
use crate::failure::{Failure, Fault, Result};
use crate::http::{Connection, Reply, Request, Status};
use crate::json::Object;
use crate::paths;
use crate::platform::Worker;
use crate::pump::{self, Reader};
use crate::state::Note;
use crate::state::{Job, JobEnd, Kind, LARGE_TRANSFER_BYTES, Reach, Subject, detail_size};
use crate::storage::{Change, Unpack};
use crate::upload;
use crate::vfs::{self, MAX_WALK_DEPTH, Step};
use crate::{archive, undo};

pub(crate) fn list(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let path = query_path(request)?;
    let entry = vfs::entry_at(runtime, &path)?;
    vfs::listing(runtime, &path, &entry)
}

/// One line of JSON per entry, parents first.
pub(crate) fn tree<'a>(
    runtime: &'a Runtime,
    request: &'a Request,
    _: &mut Connection,
    _: &'a str,
) -> Result<Reply<'a>> {
    let path = query_path(request)?;
    let entry = vfs::entry_at(runtime, &path)?;
    let depth = request
        .number("depth", Failure::InvalidDepth)?
        .map_or(MAX_WALK_DEPTH, |depth: usize| depth.min(MAX_WALK_DEPTH));
    let language = runtime.state.settings().language;
    Ok(Reply::lines(move |out| {
        vfs::walk(runtime, &path, &entry, depth, &mut |at, step| {
            let line = Object::new().string("path", at);
            Ok(out.line(match step {
                Step::Entry(entry) if entry.is_folder => line.bool("dir", true),
                Step::Entry(entry) if vfs::is_unreadable(at) => {
                    line.number("size", entry.size).bool("unreadable", true)
                }
                Step::Entry(entry) => line.number("size", entry.size),
                Step::Unread(fault) => fault.json(line, language),
            })?)
        })
    }))
}

struct Digest {
    crc: Option<crc32fast::Hasher>,
    sha: Option<sha2::Sha256>,
}

impl io::Write for Digest {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(h) = &mut self.crc {
            h.update(bytes);
        }
        if let Some(h) = &mut self.sha {
            sha2::Digest::update(h, bytes);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(crate) fn hash(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let path = &query_path(request)?;
    let entry = vfs::entry_at(runtime, path)?;
    let (crc, sha) = match request.query("algo").as_deref() {
        None | Some("") => (true, true),
        Some("crc32") => (true, false),
        Some("sha256") => (false, true),
        Some(_) => return Err(Failure::UnknownAlgorithm.into()),
    };
    if entry.is_folder {
        return Err(Failure::NotAFile.into());
    }
    let file = runtime.fs.open(path)?;
    let size = file.size();
    let active = runtime.state.begin(Job::new(Kind::Hash, Subject::Path(path.into())), size, Reach::Anywhere);
    let mut digest =
        Digest { crc: crc.then(crc32fast::Hasher::new), sha: sha.then(<sha2::Sha256 as sha2::Digest>::new) };
    let result = pump::digest(
        runtime.system.as_ref(),
        &active.transfer,
        Reader { file, offset: 0, remaining: size },
        &mut digest,
    );
    if active.transfer.is_cancelled() {
        return Err(Failure::Cancelled.into());
    }
    if let Err(error) = result {
        let fault = Fault::of_io(&error);
        active.close(&Err::<(), _>(fault.clone()));
        return Err(fault);
    }
    let mut body = Object::new().string("path", path).number("size", size);
    if let Some(h) = digest.crc {
        body = body.string("crc32", &format!("{:08x}", h.finalize()));
    }
    if let Some(h) = digest.sha {
        body = body.string("sha256", &format!("{:x}", sha2::Digest::finalize(h)));
    }
    if size > LARGE_TRANSFER_BYTES {
        runtime.state.log(Note::file_hashed(path, active.transfer.figures()));
    }
    active.end(JobEnd::Done);
    Ok(Reply::json(Status::OK, body))
}

/// Starts Files' extraction job with its default choices.
pub(crate) fn extract(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let raw = request.query("path").ok_or(Failure::MissingPath)?;
    let path = paths::normalize(&raw).ok_or(Failure::InvalidPath)?;
    let how = Unpack::default();
    let target = how.destination(&path);
    // Only the undo space's own code reads or writes it.
    if (Change::Extract { archive: path.clone(), how }).touches_undo() {
        return Err(Failure::UndoPrivate.into());
    }
    vfs::refuse_copy(runtime, &path)?;
    vfs::refuse_change(runtime, &target)?;
    if vfs::entry_at(runtime, &path)?.is_folder {
        return Err(Failure::NotAFile.into());
    }
    let inspection = archive::inspect(runtime.fs.as_ref(), &path)?;
    if let Some(refusal) = inspection.refusal {
        let language = Language::DEFAULT;
        let detail = match refusal {
            archive::Refusal::SmallerDictionary { dictionary, advised } => language.fill(
                Label::LogExtractDictionaryTooLarge,
                &[paths::name(&path), &detail_size(dictionary), &detail_size(advised)],
            ),
            archive::Refusal::AnotherFormat { size, advised } => {
                let reason = language.fill(Label::LogExtractTooLarge, &[paths::name(&path)]);
                let size = format!("{}: {}", language.text(Label::FactArchiveSize), detail_size(size));
                let advised = language.fill(Label::ValueOrLess, &[&detail_size(advised)]);
                format!("{reason}; {size}; {}: {advised}", language.text(Label::FactFitsConsole))
            }
        };
        return Err(Fault { failure: Failure::ArchiveTooLarge, detail: Some(detail) });
    }
    if runtime.fs.stat(&target).is_ok() {
        return Err(Failure::Exists.into());
    }
    let total = inspection.contents.map_or(0, |contents| contents.bytes);
    if undo::make_room(runtime.card.as_ref(), &runtime.state, total)? < total {
        return Err(Failure::StorageFull.into());
    }
    let (fs, sd, state) = (runtime.fs.clone(), runtime.card.clone(), runtime.state.clone());
    let job = Box::new(move || archive::extract(fs.as_ref(), sd.as_ref(), &state, &path, how, Reach::Anywhere));
    runtime.system.spawn(Worker::Extract, job)?;
    Ok(Reply::json(Status::ACCEPTED, Object::new().bool("queued", true)))
}

/// Bytes held for a resumable upload.
pub(crate) fn part(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    _: &str,
) -> Result<Reply<'static>> {
    let raw = request.query("path").ok_or(Failure::MissingPath)?;
    let path = paths::normalize(&raw).ok_or(Failure::InvalidPath)?;
    vfs::refuse_change(runtime, &path)?;
    upload::part(runtime, request, connection.peer, &path)
}
