//! Play later: listing it, adding to it, taking off.

use super::store::{Choices, Head, facts, installed};
use super::titles::title_id;
use crate::ctx::Runtime;
use crate::failure::Result;
use crate::games::play_later::{self, Marked};
use crate::http::{Connection, Reply, Request, Status};
use crate::json::Object;
use crate::store::Section;
use crate::store::later::{self, Narrowed, View};
use crate::time;

fn row(marked: &Marked, obj: Object) -> Object {
    facts(obj, marked.entry.id, marked.name(), marked.game.as_ref())
        .bool("installed", marked.is_installed)
        .bool("listed", true)
        .number("added", marked.entry.added)
        .bool("found", marked.game.is_some())
}

/// A window of the list, with or without a table.
#[optimize(size)]
pub(crate) fn list(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let Choices { filter, kind, genre, sort, text, first, count } = Choices::of(request, Section::PlayLater)?;
    let shelf = runtime.state.shelf();
    let listing = later::read(&shelf, runtime.card.as_ref(), &installed(runtime)?)?;
    let marked = listing.marked;
    let Narrowed { shown, counts } = later::narrow(&View { filter, kind, genre, sort, text }, &marked);
    let head = Head {
        check: shelf.share().games,
        has_table: listing.has_table,
        total: marked.len(),
        matched: shown.len(),
        counts,
        first,
    };
    let frame = head.json(Section::PlayLater).array_field("games");
    let window = shown.into_iter().skip(first).take(count);
    Ok(Reply::rows(frame, window, move |at, obj| row(&marked[usize::from(at)], obj)))
}

/// The title a change is about.
fn id(request: &Request) -> Result<u64> {
    title_id(&request.query("id").unwrap_or_default())
}

/// Lists the table's title `id`; answers when it was added.
#[optimize(size)]
pub(crate) fn add(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let (id, shelf) = (id(request)?, runtime.state.shelf());
    let added = later::add(&shelf, runtime.card.as_ref(), id, time::now(), &installed(runtime)?)?;
    Ok(Reply::json(Status::OK, Object::new().bool("listed", true).number("added", added)))
}

/// Takes title `id` off the list, on it or not.
pub(crate) fn remove(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    play_later::remove(runtime.card.as_ref(), id(request)?)?;
    Ok(Reply::json(Status::OK, Object::new().bool("listed", false)))
}
