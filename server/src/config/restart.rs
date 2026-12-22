//! Settings a running server takes only as it starts.

use super::Settings;
use super::registry::{PAGE, PageRow};

/// Edited settings by when they take effect while serving.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Split {
    /// Taken at once; the server keeps running.
    pub now: Settings,
    /// What the server restarts into; none when `now` is all.
    pub restart: Option<Settings>,
}

/// Whether a server started with `before` must restart for `after`.
pub fn needs_restart(before: &Settings, after: &Settings) -> bool {
    let kept =
        |settings: &Settings| (settings.port, settings.has_mdns, settings.has_web_page, settings.has_nand_access());
    kept(before) != kept(after)
}

/// `edited` while `served` runs: what applies now, what restarts.
pub fn split(served: &Settings, edited: &Settings) -> Split {
    if !needs_restart(served, edited) {
        return Split { now: *edited, restart: None };
    }
    // Closing NAND never waits; opening it does.
    let nand = served.has_nand_access() && edited.has_nand_access();
    let (web, port, mdns) = (served.has_web_page, served.port, served.has_mdns);
    Split {
        now: Settings { has_web_page: web, port, has_mdns: mdns, is_nand_on: nand, ..*edited },
        restart: Some(*edited),
    }
}

/// `current` once a restart into `waiting` applied it.
pub fn restarted(current: &Settings, waiting: &Settings) -> Settings {
    let Settings { has_web_page: web, port, has_mdns: mdns, is_debug: debug, is_nand_on: nand, .. } = *waiting;
    Settings { has_web_page: web, port, has_mdns: mdns, is_debug: debug, is_nand_on: nand, ..*current }
}

/// `current` with the NAND access `before` had, once closed.
pub fn with_nand_back(current: &Settings, before: &Settings) -> Settings {
    if !before.has_nand_access() || current.has_nand_access() {
        return *current;
    }
    Settings { is_debug: before.is_debug, is_nand_on: before.is_nand_on, ..*current }
}

/// Settings page rows whose value `after` changes from `before`.
pub fn changed_rows<'a>(before: &'a Settings, after: &'a Settings) -> impl Iterator<Item = &'static PageRow> + 'a {
    PAGE.iter().filter(|row| row.entry.differs(before, after))
}

#[cfg(test)]
mod tests;
