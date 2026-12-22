//! The JSON API under `/:api/`.

use crate::failure::{Failure, Result};
use crate::http::Request;
use crate::paths;

pub(crate) mod backups;
pub(crate) mod debug;
pub(crate) mod files;
pub(crate) mod play_later;
pub(crate) mod remote;
pub(crate) mod status;
pub(crate) mod store;
pub(crate) mod titles;
pub(crate) mod undo;
pub(crate) mod web_theme;

/// Where the API lives among the paths.
pub(crate) const PREFIX: &str = "/:api/";

/// The `path` of the query, or the root.
pub(crate) fn query_path(request: &Request) -> Result<String> {
    let raw = request.query("path").unwrap_or_else(|| "/".into());
    paths::normalize(&raw).ok_or_else(|| Failure::InvalidPath.into())
}
