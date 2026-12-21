//! The screens' pictures for a watching page.

use std::io::{BufWriter, Write};
use std::time::Instant;

use crate::auth::{authorize, has_page_header};
use crate::ctx::Runtime;
use crate::failure::{Failure, Result};
use crate::http::{Connection, Reply, Request, Status, media};
use crate::mirror::GATHERED_BYTES;
use crate::period::PICTURE_SEND;
use crate::state::{Ask, MOST_PRESS_BYTES, Realm, Watch};

/// The pictures after `since`, once one is newer; else nothing.
pub(crate) fn frame(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    _: &str,
) -> Result<Reply<'static>> {
    from_page(request)?;
    let since = number(request, "since")?.unwrap_or(0);
    let watcher = watcher(request)?;
    let ask = Ask { watcher, since, until: Instant::now() + connection.picture_wait() };
    let give_up = || runtime.is_crowded() || runtime.is_stopped();
    let watched = runtime.state.watch(ask, &give_up);
    // Kept open, the next question would take this worker again.
    connection.closes |= give_up();
    if matches!(watched, Watch::Full) {
        return Err(Failure::RemoteBusy.into());
    }
    // A PIN set or changed meanwhile shuts the page out.
    authorize(runtime, request, connection, Realm::Normal)?;
    let Watch::Answer(answer) = watched else { return Ok(Reply::new(Status::NO_CONTENT)) };
    // A page that stops reading lets its answer go.
    connection.send_within(PICTURE_SEND);
    let headers = [("Content-Type", media::OCTET_STREAM), ("Cache-Control", "no-store")];
    // Held until written: the page's next answer waits for it.
    let length = answer.size() as u64;
    Ok(Reply::new(Status::OK).with(headers).stream(Some(length), move |out| {
        // Small parts leave together, large ones straight.
        let mut gathered = BufWriter::with_capacity(GATHERED_BYTES, out);
        answer.write_to(&mut gathered)?;
        Ok(gathered.flush()?)
    }))
}

/// Page `w` stopped watching; its question ends at once.
pub(crate) fn leave(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    from_page(request)?;
    runtime.state.leave(watcher(request)?);
    Ok(Reply::new(Status::NO_CONTENT))
}

/// Watching page `w`'s presses, kept in order for the app.
pub(crate) fn input(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    _: &str,
) -> Result<Reply<'static>> {
    from_page(request)?;
    let watcher = watcher(request)?;
    let text = connection.body_text(MOST_PRESS_BYTES + 1)?;
    if text.len() > MOST_PRESS_BYTES {
        return Err(Failure::TooLarge.into());
    }
    runtime.state.press(watcher, &text, Instant::now())?;
    Ok(Reply::new(Status::NO_CONTENT))
}

/// Refuses picture tags and links; other sites cannot send it.
fn from_page(request: &Request) -> Result<()> {
    if has_page_header(request) { Ok(()) } else { Err(Failure::CrossSite.into()) }
}

/// The query's number `name`, if it has one.
fn number(request: &Request, name: &str) -> Result<Option<u32>> {
    let parsed = request.query(name).map(|text| text.parse::<u32>().map_err(|_| Failure::InvalidRequest));
    Ok(parsed.transpose()?)
}

/// The page's id, never zero.
fn watcher(request: &Request) -> Result<u32> {
    Ok(number(request, "w")?.filter(|id| *id != 0).ok_or(Failure::InvalidRequest)?)
}
