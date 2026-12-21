//! The undo space: entries, restoring one, deleting for good.

use crate::ctx::Runtime;
use crate::failure::{Failure, Result};
use crate::http::{Connection, Reply, Request, Status};
use crate::json::Object;
use crate::paths;
use crate::undo::{self, Entry, Item, Restored};

/// The entry named by the `id` query.
#[optimize(size)]
fn id(request: &Request) -> Result<u32> {
    request.number("id", Failure::InvalidUndoId)?.ok_or_else(|| Failure::InvalidUndoId.into())
}

#[optimize(size)]
fn item(item: &Item) -> Object {
    let obj = Object::new()
        .string("kind", item.kind.as_str())
        .string("path", &item.path)
        .optional_string("to", item.to.as_deref());
    obj.bool("dir", item.is_folder).number("bytes", item.bytes)
}

#[optimize(size)]
fn entry(entry: &Entry) -> Object {
    let mut items = Vec::new();
    for each in &entry.items {
        items.push(item(each));
    }
    let obj = Object::new().number("id", u64::from(entry.id)).number("when", entry.when).number("bytes", entry.bytes());
    obj.number("tickets", entry.tickets() as u64).objects("items", items)
}

/// Every entry, newest first, with the space's size and use.
#[optimize(size)]
pub(crate) fn list(runtime: &Runtime, _: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let entries = undo::entries(runtime.card.as_ref(), &runtime.state)?;
    let (mut rows, mut used) = (Vec::new(), 0);
    for each in entries.iter().rev() {
        rows.push(entry(each));
        used += each.bytes();
    }
    let obj = Object::new().number("size", undo::limit(&runtime.state.settings())).number("used", used);
    Ok(Reply::json(Status::OK, obj.objects("entries", rows)))
}

#[optimize(size)]
fn restored(id: Option<u32>, restored: &Restored, runtime: &Runtime) -> Object {
    let language = runtime.state.settings().language;
    let (mut placed, mut failed) = (Vec::new(), Vec::new());
    for each in &restored.placed {
        placed.push(Object::new().string("path", &each.path).string("at", &each.at));
    }
    for (path, fault) in &restored.failed {
        failed.push(fault.json(Object::new().string("path", path), language));
    }
    let obj = Object::new()
        .optional_number("id", id.map(u64::from))
        .objects("restored", placed)
        .strings("missing", &restored.missing);
    obj.objects("failed", failed).optional_number("kept", restored.kept.map(u64::from))
}

/// Brings entry `id`, or a folder's newest, back.
#[optimize(size)]
pub(crate) fn restore(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    _: &str,
) -> Result<Reply<'static>> {
    if let Some(folder) = request.query("folder") {
        let folder = paths::normalize(&folder).ok_or(Failure::InvalidPath)?;
        let done = undo::restore_in_job(runtime.card.as_ref(), &runtime.state, &folder)?;
        let body =
            done.map_or_else(|| Object::new().objects("restored", Vec::new()), |done| restored(None, &done, runtime));
        return Ok(Reply::json(Status::OK, body));
    }
    let id = id(request)?;
    let (card, titles) = (runtime.card.as_ref(), runtime.system.as_ref());
    let done = undo::restore_job(card, &runtime.state, titles, id, Some(connection.peer))?;
    Ok(Reply::json(Status::OK, restored(Some(id), &done, runtime)))
}

/// Deletes the entry `id` for good; ticket copies stay.
#[optimize(size)]
pub(crate) fn forget(
    runtime: &Runtime,
    request: &Request,
    connection: &mut Connection,
    _: &str,
) -> Result<Reply<'static>> {
    let id = id(request)?;
    let (card, peer) = (runtime.card.as_ref(), Some(connection.peer));
    let entry = undo::forget_job(card, &runtime.state, id, peer, undo::Warned::No)?;
    Ok(Reply::json(Status::OK, Object::new().number("id", u64::from(id)).number("bytes", entry.bytes())))
}
