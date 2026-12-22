//! Play later: adding a game and taking one off.

use super::store::installed;
use super::titles::title_id;
use crate::ctx::Runtime;
use crate::failure::Result;
use crate::games::play_later;
use crate::http::{Connection, Reply, Request, Status};
use crate::json::Object;
use crate::store::later;
use crate::time;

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
