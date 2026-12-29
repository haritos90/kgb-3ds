//! Links sent to install, each answered at once.

use crate::ctx::Runtime;
use crate::failure::{Failure, Result};
use crate::http::media::FORM_TYPE;
use crate::http::{Connection, Reply, Request, Status};
use crate::install::link::{MOST_LINKS_BODY, Verdict, logged};
use crate::json::Object;
use crate::paths;

/// The field each link comes in, in query or form.
const LINK_FIELD: &str = "url";

/// The `url` fields of a form body, one per line.
fn form_links(body: &str) -> String {
    let mut links = Vec::new();
    for pair in body.split('&') {
        if let Some((name, value)) = pair.split_once('=')
            && paths::decode(name, true).as_deref() == Some(LINK_FIELD)
            && let Some(link) = paths::decode(value, true)
        {
            links.push(link);
        }
    }
    links.join("\n")
}

/// Every link sent: `url` fields, then the body's lines.
fn sent(request: &Request, connection: &mut Connection) -> Result<String> {
    if request.length.is_some_and(|length| length > MOST_LINKS_BODY as u64) {
        return Err(Failure::TooManyLinks.into());
    }
    let body = connection.body_text(MOST_LINKS_BODY + 1)?;
    if body.len() > MOST_LINKS_BODY {
        return Err(Failure::TooManyLinks.into());
    }
    let is_form = request.header("content-type").is_some_and(|kind| kind.starts_with(FORM_TYPE));
    let body = if is_form { form_links(&body) } else { body };
    let mut links: Vec<String> = request.queries(LINK_FIELD).into_iter().map(std::borrow::Cow::into_owned).collect();
    links.push(body);
    Ok(links.join("\n"))
}

/// Queues the links sent; the answer gives each one's verdict.
pub(super) fn post(runtime: &Runtime, request: &Request, connection: &mut Connection) -> Result<Reply<'static>> {
    let text = sent(request, connection)?;
    let verdicts = runtime.installer.install_links(&text)?;
    let language = runtime.state.settings().language;
    let entry = |verdict: &Verdict| {
        let entry =
            Object::new().string("link", logged(&verdict.link).as_ref()).bool("queued", verdict.refused.is_none());
        match &verdict.refused {
            Some(fault) => fault.json(entry, language),
            None => entry,
        }
    };
    let queued = verdicts.iter().filter(|verdict| verdict.refused.is_none()).count();
    let body = Object::new().number("queued", queued as u64).objects("links", verdicts.iter().map(entry));
    // With nothing queued, the first refusal answers for all.
    match verdicts.iter().find_map(|verdict| verdict.refused.as_ref()).filter(|_| queued == 0) {
        Some(fault) => Ok(Reply::json(Status::from(fault.failure), fault.json(body, language))),
        None => Ok(Reply::json(Status::ACCEPTED, body)),
    }
}
