//! Installs over HTTP: direct, ranged, resumed and spooled.

use std::io;
use std::net::IpAddr;
use std::time::Instant;

use super::crowd::Crowd;
use super::park::{Parked, Report, Unparked};
use super::prefix::{Check, Checked, Prefix, is_homebrew, package, placed_target, settle};
use super::run::Closing;
use super::saves::{Left, SaveGuard};
use super::{Counted, Installed, Installer, Live, Origin, Reservation, Warnings};
use crate::auth::base64;
use crate::card::{self, dirs};
use crate::cia;
use crate::ctx::Runtime;
use crate::failure::{Failure, Fault, Result};
use crate::file_type;
use crate::http::{Connection, Method, Reply, Request, Status};
use crate::json::Object;
use crate::paths;
use crate::pump::{self, Sink};
use crate::signature::Release;
use crate::state::{Claimed, Job, JobEnd, Kind, Subject, UploadAsk, Versions, install_claim_key};
use crate::storage;
use crate::title_id;
use crate::titles::dsiware;
use crate::upload::{self, Put, Span};
use crate::vfs;

mod link;
mod spool;

use spool::Spool;

/// The line of the release's `version.txt`, sent with this app.
const RELEASE_HEADER: &str = concat!("x-", lang::app_id!(), "-release");
/// That file's signature, `version.txt.sig`, in base64.
const SIGNATURE_HEADER: &str = concat!("x-", lang::app_id!(), "-signature");

/// The answer for bytes held toward a resumable upload.
fn received(bytes: u64, token: &str) -> Reply<'static> {
    let reply = Reply::json(Status::ACCEPTED, upload::received(bytes));
    if token.is_empty() { reply } else { reply.header(upload::UPLOAD_HEADER, token.to_string()) }
}

/// Keeps a paused direct install's claim reservation.
fn hold_direct(claimed: &Claimed, total: u64, peer: IpAddr) -> (String, Option<u64>) {
    match &claimed.tag {
        Some(tag) => {
            let lease = claimed.claim.hold_part(total, peer, tag.clone(), None);
            (tag.as_str().into(), Some(lease))
        }
        None => (String::new(), None),
    }
}

pub(super) fn add_warnings(body: Object, warnings: Warnings) -> Object {
    let body = match warnings.dsiware {
        Some(held) => body.object("dsiware", dsiware::json(held)),
        None => body,
    };
    if warnings.needs_seed { body.bool("needs_seed", true) } else { body }
}

fn installed(done: &Installed) -> Reply<'static> {
    let save = done.save.as_str();
    let body = Object::new()
        .bool("ok", true)
        .string("title", &title_id::hex(done.title).to_string())
        .string("media", done.media.as_str())
        .optional_string("save", (!save.is_empty()).then_some(save))
        .optional_string("save_backup", done.save_backup.as_deref());
    let body = add_warnings(body, Warnings { dsiware: done.dsiware, needs_seed: done.needs_seed });
    Reply::json(Status::CREATED, if done.is_restarting { body.bool("restarting", true) } else { body })
}

impl Installer {
    /// Ends a ranged request: installed, parked or failed.
    #[optimize(size)]
    fn settle(
        &self,
        slot: Reservation<'_>,
        pumped: (io::Result<u64>, Sink),
        span: Span,
        live: Live,
        (claimed, peer): (&Claimed, IpAddr),
        kept: &mut Left,
    ) -> Result<Reply<'static>> {
        let (result, sink) = pumped;
        let transfer = live.active.transfer.clone();
        match result {
            Ok(_) if !transfer.is_cancelled() && !span.is_last() => {
                let held = transfer.done();
                let (token, lease) = hold_direct(claimed, span.total, peer);
                self.park(slot, live, sink, lease);
                Ok(received(held, &token))
            }
            Err(error) if !transfer.is_cancelled() && pump::is_dropped(&error) => {
                let (_, lease) = hold_direct(claimed, span.total, peer);
                self.park(slot, live, sink, lease);
                Err(Failure::Paused.into())
            }
            result => {
                claimed.claim.release_part();
                let Live { name, title, media, active, check, seed, save, .. } = live;
                let needs_seed = seed.as_ref().is_some_and(cia::SeedWatch::needs_seed) || transfer.needs_seed();
                let outcome = match result {
                    Ok(_) => self.close(sink, &active, Closing { title, media, name, check, needs_seed, save }, kept),
                    Err(error) => {
                        sink.cancel();
                        save.kept_on_failure(&name, kept);
                        Err(error.into())
                    }
                };
                drop((slot, active));
                let done = match outcome {
                    Err(_) if transfer.is_cancelled() => return Err(Failure::Cancelled.into()),
                    outcome => outcome?,
                };
                let done = self.alone(done, transfer.versions());
                self.record_sent(&transfer, &done);
                Ok(installed(&done))
            }
        }
    }
}

/// The package name an install request ends in.
fn named(rest: &str) -> Result<&str> {
    if rest.is_empty() {
        Err(Failure::MissingInstallName.into())
    } else if paths::is_valid_name(rest) {
        Ok(rest)
    } else {
        Err(Failure::InvalidPath.into())
    }
}
/// The signed release a client sent with its package.
fn presented(runtime: &Runtime, request: &Request) -> Result<Option<Release>> {
    let wrong = || Fault::from(Failure::ReleaseSignatureWrong);
    match (request.header(RELEASE_HEADER), request.header(SIGNATURE_HEADER)) {
        (None, None) => Ok(None),
        (Some(line), Some(signature)) => {
            let signature = base64::decode(signature).ok_or_else(wrong)?;
            Release::vouched(&runtime.installer.release_key, line, &signature).map(Some).ok_or_else(wrong)
        }
        _ => Err(wrong()),
    }
}
/// Queues the card package `path` names, else the links sent.
#[optimize(size)]
pub(crate) fn post(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    _: &str,
) -> Result<Reply<'static>> {
    if request.query("path").is_none() {
        return link::post(runtime, request, connection);
    }
    from_card(runtime, request)
}
/// Queues the card package `path` names; `delete=1` removes it after.
#[optimize(size)]
fn from_card(runtime: &Runtime, request: &Request) -> Result<Reply<'static>> {
    let raw = request.query("path").ok_or(Failure::MissingPath)?;
    let source = paths::normalize(&raw).ok_or(Failure::InvalidPath)?;
    // Nothing is installed out of the undo space.
    if storage::is_undo(&source) {
        return Err(Failure::UndoPrivate.into());
    }
    let deletes_source = request.flag("delete");
    if deletes_source {
        vfs::refuse_change(runtime, &source)?;
    } else {
        vfs::refuse_copy(runtime, &source)?;
    }
    let release = presented(runtime, request)?;
    let name = paths::name(&source);
    let warnings = runtime.installer.install_file_admitted(&source, name, Crowd::alone(), |prefix| {
        prefix.vouch(runtime.system.as_ref(), release)?;
        Ok(Origin::Card { deletes_source, chosen: None })
    })?;
    Ok(Reply::json(Status::ACCEPTED, add_warnings(Object::new().bool("queued", true), warnings)))
}
/// True when the upload cannot resume.
fn is_final(fault: &Fault) -> bool {
    !fault.is_paused() && fault.failure != Failure::ResumeMismatch
}

/// Takes the package named by what follows `install/`.
#[optimize(size)]
pub(crate) fn put(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    rest: &str,
) -> Result<Reply<'static>> {
    let name = named(rest)?;
    let size = upload::span(request)?.map(|span| span.total).or(request.length).unwrap_or(0);
    if file_type::destination(name).is_some() {
        return place(runtime, request, connection, name, size);
    }
    let started = Instant::now();
    let mut left = Left::default();
    let result = upload(runtime, request, connection, name, &mut left);
    if let Err(fault) = &result
        && is_final(fault)
    {
        runtime.installer.record(name, size, Versions::default(), started.elapsed(), Some(fault), left);
    }
    result
}
/// Stores a `.3dsx` or DS file for its launcher.
#[optimize(size)]
fn place(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    name: &str,
    size: u64,
) -> Result<Reply<'static>> {
    let started = Instant::now();
    let stored = placed_target(runtime.fs.as_ref(), name).and_then(|target| {
        if is_homebrew(name) {
            card::ensure_dir(runtime.card.as_ref(), dirs::HOMEBREW)?;
        }
        let put = upload::put(runtime, request, connection, &target, false)?;
        let path = if matches!(put, Put::Done { .. }) { settle(runtime.fs.as_ref(), &target)? } else { target };
        Ok((put, Object::new().bool("ok", true).string("path", &path)))
    });
    match stored {
        Ok((Put::Partial { received: n, token }, _)) => Ok(received(n, &token)),
        Ok((Put::Done { .. }, body)) => {
            // The homebrew list is read again within the install.
            let refreshing = runtime.state.begin_install(Some(connection.peer), name, size, Versions::default());
            refreshing.transfer.add_done(size);
            let stale = runtime.installer.await_listing();
            drop(refreshing);
            runtime.installer.record_installed(name, size, Versions::default(), started.elapsed(), stale);
            Ok(Reply::json(Status::CREATED, body))
        }
        Err(fault) => {
            if is_final(&fault) {
                runtime.installer.record(
                    name,
                    size,
                    Versions::default(),
                    started.elapsed(),
                    Some(&fault),
                    Left::default(),
                );
            }
            Err(fault)
        }
    }
}
/// Installs a package as it arrives; spools behind another.
#[optimize(size)]
fn upload(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    name: &str,
    kept: &mut Left,
) -> Result<Reply<'static>> {
    upload::refuse_if_closing(runtime)?;
    package(name)?;
    let release = presented(runtime, request)?;
    let span = upload::span(request)?;
    let token = upload::token(request)?;
    let peer = connection.peer;
    let ask = match span {
        Some(span) if span.start > 0 => UploadAsk::Resume { peer, total: span.total, token },
        _ => UploadAsk::Start { peer, token, is_ranged: span.is_some() },
    };
    let claimed = runtime.state.claim_upload(&install_claim_key(name), Some(connection.stream.clone()), ask, || {
        upload::issue_token(runtime.system.as_ref())
    })?;
    upload::reap_parts(runtime, &claimed);
    if let Some(span) = span
        && span.start > 0
    {
        return resume(runtime, connection, name, span, release, &claimed, kept);
    }
    if claimed.is_restart {
        let is_spool = |job: &Job| job.kind == Kind::Upload && job.subject == Subject::Name(name.into());
        runtime.state.end_held(is_spool, &JobEnd::Cancelled);
    }
    let mut carried = runtime.installer.discard(name, Report::Quiet);
    card::discard(runtime.fs.as_ref(), &runtime.installer.part_spool(name));
    let fresh = Fresh { name, release, span, claimed: &claimed };
    let outcome = upload_fresh(runtime, request, connection, fresh, &mut carried, kept);
    if let Some((_, save)) = carried {
        save.kept_on_failure(name, kept);
    }
    outcome
}
/// Fresh HTTP upload metadata before reading the package head.
struct Fresh<'a> {
    name: &'a str,
    release: Option<Release>,
    span: Option<Span>,
    claimed: &'a Claimed,
}
#[optimize(size)]
fn upload_fresh(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    fresh: Fresh<'_>,
    carried: &mut Option<(u64, SaveGuard)>,
    kept: &mut Left,
) -> Result<Reply<'static>> {
    let Fresh { name, release, span, claimed } = fresh;
    let total = span.map(|span| span.total).or(request.length);
    let slot = runtime.installer.reserve();
    upload::refuse_if_closing(runtime)?;
    if slot.is_none() {
        spool::fits(runtime, total)?;
    }
    let mut prefix = Prefix::read(connection, name)?;
    runtime.state.received(Some(connection.peer), prefix.length as u64);
    prefix.validate(runtime.system.as_ref(), runtime.card.as_ref(), &runtime.state, total)?;
    prefix.vouch(runtime.system.as_ref(), release)?;
    runtime.state.aim_update(prefix.update_target(runtime.system.as_ref()));
    let size = total.unwrap_or(prefix.total);
    if let Some(slot) = slot {
        let same = carried.take_if(|(id, _)| *id == prefix.title).map(|(_, save)| save);
        return direct(runtime, connection, slot, Direct { prefix, name, size, span, carried: same }, claimed, kept);
    }
    let file = if span.is_some() { runtime.installer.part_spool(name) } else { runtime.installer.queue_file(name) };
    let to = Spool { file: &file, name, span, release: prefix.release.clone() };
    let queued = spool::start(runtime, connection, prefix, size, total, &to, claimed);
    spool::respond(runtime, queued, &file, claimed)
}
/// One direct install's parsed header and carried backup guard.
struct Direct<'a> {
    prefix: Prefix,
    name: &'a str,
    size: u64,
    span: Option<Span>,
    carried: Option<SaveGuard>,
}
/// Installs straight from the socket, holding the install slot.
#[optimize(size)]
fn direct(
    runtime: &Runtime,
    connection: &mut Connection,
    slot: Reservation<'_>,
    job: Direct<'_>,
    claimed: &Claimed,
    kept: &mut Left,
) -> Result<Reply<'static>> {
    let Direct { mut prefix, name, size, span, carried } = job;
    let peer = connection.peer;
    let versions = prefix.versions(runtime.system.as_ref());
    let active = runtime.state.begin_install(Some(peer), name, size, versions);
    runtime.installer.mark_transfer(&active.transfer, &prefix, versions);
    if let Some(span) = span {
        let (sink, save) = runtime.installer.open_with(&prefix, &active, name, carried, kept, connection)?;
        let (title, media, check, seed) = (prefix.title, prefix.media(), Check::of(&prefix), prefix.seed.take());
        let mut live = Live { name: name.into(), total: size, title, media, active, check, seed, save };
        drop(prefix);
        let pumped = pump_range(runtime, connection, &mut live, sink);
        return runtime.installer.settle(slot, pumped, span, live, (claimed, peer), kept);
    }
    let done = runtime.installer.consume_with(connection, prefix, &active, name, Counted::Network, carried, kept)?;
    let done = runtime.installer.alone(done, active.transfer.versions());
    runtime.installer.record_sent(&active.transfer, &done);
    Ok(installed(&done))
}
/// Pumps one range of a direct install.
#[optimize(size)]
fn pump_range(runtime: &Runtime, connection: &mut Connection, live: &mut Live, sink: Sink) -> (io::Result<u64>, Sink) {
    let transfer = &live.active.transfer;
    let source = &mut Checked::new(connection, live.check.as_mut(), live.seed.as_mut(), Some(transfer));
    pump::upload(runtime.system.as_ref(), Some(runtime.state.as_ref()), transfer, source, sink)
}
/// Continues a ranged install upload, direct or spooled.
#[optimize(size)]
fn resume(
    runtime: &Runtime,
    connection: &mut Connection,
    name: &str,
    span: Span,
    release: Option<Release>,
    claimed: &Claimed,
    kept: &mut Left,
) -> Result<Reply<'static>> {
    if let Some(Unparked { slot, parked }) = runtime.installer.unpark(name, span.start, span.total)? {
        let Parked { mut live, sink, .. } = parked;
        let peer = connection.peer;
        let pumped = pump_range(runtime, connection, &mut live, sink);
        return runtime.installer.settle(slot, pumped, span, live, (claimed, peer), kept);
    }
    let file = runtime.installer.part_spool(name);
    match card::metadata(runtime.fs.as_ref(), &file)? {
        Some(entry) if !entry.is_folder && entry.size == span.start => {}
        _ => return Err(Failure::ResumeMismatch.into()),
    }
    let to = Spool { file: &file, name, span: Some(span), release };
    let queued = spool::append(runtime, connection, span, &to, claimed);
    spool::respond(runtime, queued, &file, claimed)
}
/// Bytes held for a resumable install; ends a stalled one.
#[optimize(size)]
pub(crate) fn part(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    rest: &str,
) -> Result<Reply<'static>> {
    let name = named(rest)?;
    let peer = connection.peer;
    if file_type::destination(name).is_some() {
        return upload::part(runtime, request, peer, &placed_target(runtime.fs.as_ref(), name)?);
    }
    let token = upload::token(request)?;
    let size = request.query("size").and_then(|text| text.parse::<u64>().ok());
    let ask = if request.method == Method::Delete {
        UploadAsk::Delete { peer, token }
    } else {
        UploadAsk::Probe { peer, token, size }
    };
    let claimed = runtime
        .state
        .claim_upload(&install_claim_key(name), None, ask, || upload::issue_token(runtime.system.as_ref()))?;
    upload::reap_parts(runtime, &claimed);
    let file = runtime.installer.part_spool(name);
    let spooled = card::metadata(runtime.fs.as_ref(), &file)?.filter(|entry| !entry.is_folder);
    let is_spool = |job: &Job| job.kind == Kind::Upload && job.subject == Subject::Name(name.into());
    if request.method == Method::Delete {
        if token.is_none() || claimed.has_held {
            runtime.state.end_held(is_spool, &JobEnd::Cancelled);
            runtime.installer.discard(name, Report::Record);
            if spooled.is_some() {
                runtime.fs.remove_file(&file)?;
            }
            claimed.claim.release_part();
        }
        return Ok(Reply::new(Status::NO_CONTENT));
    }
    if !claimed.has_held {
        return Ok(Reply::json(Status::OK, upload::received(0)));
    }
    runtime.installer.touch_parked(name);
    let held = runtime.installer.parked_bytes(name).or(spooled.map(|entry| entry.size)).unwrap_or(0);
    if held == 0 {
        runtime.state.end_held(is_spool, &JobEnd::Cancelled);
        claimed.claim.release_part();
    }
    let reply = Reply::json(Status::OK, upload::received(held));
    Ok(match claimed.tag.filter(|_| held > 0) {
        Some(tag) => reply.header(upload::UPLOAD_HEADER, tag.as_str().to_string()),
        None => reply,
    })
}
