//! Settings page row layout including the Games section.

use server::config::registry::{Group, HEADINGS, LIST, ListRow, PageRow, setting_at};

/// Where the Games section sits inside Settings, right before Debug.
const GAMES_AT: usize = games_at();
/// Total rows on the Settings page including the Games section.
pub(crate) const SETTINGS_ROWS: usize = LIST.len() + 3;
/// Heading indices on the Settings page including the Games heading.
pub(crate) static SETTINGS_HEADINGS: [usize; HEADINGS.len() + 1] = settings_headings();

const fn games_at() -> usize {
    let mut index = 0;
    while index < LIST.len() {
        if matches!(LIST[index], ListRow::Heading(Group::Debug)) {
            return index;
        }
        index += 1;
    }
    LIST.len()
}

const fn settings_headings() -> [usize; HEADINGS.len() + 1] {
    let mut out = [0; HEADINGS.len() + 1];
    let (mut src, mut dst) = (0, 0);
    let mut placed = false;
    while src < HEADINGS.len() {
        let heading = HEADINGS[src];
        if !placed && heading >= GAMES_AT {
            out[dst] = GAMES_AT;
            dst += 1;
            placed = true;
        }
        out[dst] = if heading >= GAMES_AT { heading + 3 } else { heading };
        dst += 1;
        src += 1;
    }
    if !placed {
        out[dst] = GAMES_AT;
    }
    out
}

#[derive(Clone, Copy)]
pub(super) enum SettingRow {
    Registry(ListRow),
    GamesHeading,
    GamesDefaultMode,
    GamesSystems,
}

pub(super) fn setting_row(index: usize) -> SettingRow {
    if index < GAMES_AT {
        SettingRow::Registry(LIST[index])
    } else if index == GAMES_AT {
        SettingRow::GamesHeading
    } else if index == GAMES_AT + 1 {
        SettingRow::GamesDefaultMode
    } else if index == GAMES_AT + 2 {
        SettingRow::GamesSystems
    } else {
        SettingRow::Registry(LIST[index - 3])
    }
}

/// The registry setting at list row `cursor`.
pub(crate) fn row_at(cursor: usize) -> PageRow {
    let index = if cursor < GAMES_AT { cursor } else { cursor.saturating_sub(3) };
    setting_at(index)
}
