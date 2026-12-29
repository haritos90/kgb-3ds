//! A game's backups: the list, and one as a ZIP.

use std::io::Write;

use super::titles::title_id;
use crate::ctx::Runtime;
use crate::dav::{attachment, ended};
use crate::failure::{Failure, Result};
use crate::http::{Connection, Reply, Request, Status, media};
use crate::json::Object;
use crate::saves::{self, Backup, Export};
use crate::state::{Job, Kind, State, Subject};
use crate::storage::saves::{Game, find as find_game};
use crate::time;

/// The game the query's `id` names.
fn game(runtime: &Runtime, request: &Request) -> Result<Game> {
    let id = title_id(&request.query("id").unwrap_or_default())?;
    Ok(find_game(runtime.system.as_ref(), id)?)
}

/// The game's backups, newest first; `when` follows the console's settings.
#[optimize(size)]
pub(crate) fn list(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let game = game(runtime, request)?;
    let settings = runtime.state.settings();
    let row = move |backup: Backup, obj: Object| {
        let info = backup.info.as_deref();
        let when = time::format_moment_tight(backup.made, settings.date, settings.time, settings.language);
        obj.string("stamp", backup.name())
            .number("made", backup.made)
            .string("when", &when)
            .number("size", backup.bytes)
            .optional_string("kind", info.map(|info| info.kind.word()))
            .optional_string("origin", info.map(|info| info.origin.word()))
            .bool("kept", info.is_some_and(|info| info.is_kept))
    };
    let listed = saves::backups(runtime.card.as_ref(), &game);
    Ok(Reply::rows(Object::new().array_field("backups"), listed, row))
}

/// One backup as a ZIP; a damaged one is refused.
#[inline(never)]
#[optimize(size)]
pub(crate) fn zip<'a>(
    runtime: &'a Runtime,
    request: &'a Request,
    connection: &mut Connection,
    _: &str,
) -> Result<Reply<'a>> {
    let game = game(runtime, request)?;
    let stamp = request.query("stamp").ok_or(Failure::NotFound)?;
    let card = runtime.card.as_ref();
    let found = saves::backups(card, &game).into_iter().find(|backup| backup.name() == stamp);
    let backup = found.ok_or(Failure::NotFound)?;
    let job = Job::new(Kind::Download, Subject::Path(backup.path.clone()));
    let active = State::begin_from(&runtime.state, connection.peer, job, 0, 0);
    let export = match Export::new(card, &game, &backup, Some(&active.transfer)) {
        Ok(export) => export,
        Err(error) => {
            let fault = ended(&error, &active.transfer);
            active.close(&Err::<(), _>(fault.clone()));
            return Err(fault);
        }
    };
    active.transfer.set_total(export.length);
    let fields = [("Content-Type", media::of_file(&export.name)), ("Cache-Control", "no-store")];
    let reply = Reply::new(Status::OK).with(fields).header("Content-Disposition", attachment(&export.name));
    Ok(reply.stream(Some(export.length), move |out| {
        out.flush()?;
        let sent = export.send(card, (runtime.system.as_ref(), &runtime.state), &active.transfer, out);
        let result = sent.as_ref().map_err(|error| ended(error, &active.transfer));
        active.close(&result);
        result.copied()
    }))
}
