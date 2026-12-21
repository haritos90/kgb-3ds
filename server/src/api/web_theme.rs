//! The one setting the web page changes: its own theme.

use crate::config::WebTheme;
use crate::ctx::Runtime;
use crate::failure::{Failure, Result};
use crate::http::{Connection, Reply, Request, Status};

/// The query key naming the theme by its settings word.
const VALUE_QUERY: &str = "value";

/// Sets the pages' theme; other settings stay as they are.
pub(crate) fn change(runtime: &Runtime, request: &Request, _: &mut Connection, _: &str) -> Result<Reply<'static>> {
    let word = request.query(VALUE_QUERY).ok_or(Failure::InvalidRequest)?;
    let theme = WebTheme::from_key(&word).ok_or(Failure::InvalidRequest)?;
    if runtime.state.settings().web_theme != theme {
        runtime.state.change_settings(|settings| settings.web_theme = theme);
    }
    Ok(Reply::new(Status::NO_CONTENT))
}
