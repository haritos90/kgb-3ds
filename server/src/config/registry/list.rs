//! The Settings list: a heading above each group's rows.

use super::{Entry, Group, PAGE, PAGE_ROWS, PageRow};

/// A row of the Settings list.
#[derive(Clone, Copy)]
pub enum ListRow {
    /// A group's name over its rows; no cursor rests here.
    Heading(Group),
    Setting(PageRow),
}

impl ListRow {
    pub fn setting(self) -> Option<PageRow> {
        match self {
            ListRow::Setting(row) => Some(row),
            ListRow::Heading(_) => None,
        }
    }
}

/// Whether page row `at` starts its group.
const fn starts_group(at: usize) -> bool {
    at == 0 || PAGE[at].row.group as usize != PAGE[at - 1].row.group as usize
}

/// How many groups have rows, each under one heading.
const GROUPS_SHOWN: usize = groups_shown();

const fn groups_shown() -> usize {
    let (mut groups, mut at) = (0, 0);
    while at < PAGE_ROWS {
        groups += starts_group(at) as usize;
        at += 1;
    }
    groups
}

/// How many rows the Settings list has, headings included.
const LIST_ROWS: usize = PAGE_ROWS + GROUPS_SHOWN;

/// The list: the page's rows, each group under its heading.
pub static LIST: [ListRow; LIST_ROWS] = list();

const fn list() -> [ListRow; LIST_ROWS] {
    // Every place is filled below.
    let mut list = [ListRow::Heading(Group::Access); LIST_ROWS];
    let (mut filled, mut at) = (0, 0);
    while at < PAGE_ROWS {
        if starts_group(at) {
            list[filled] = ListRow::Heading(PAGE[at].row.group);
            filled += 1;
        }
        list[filled] = ListRow::Setting(PAGE[at]);
        filled += 1;
        at += 1;
    }
    list
}

/// The heading rows, which the cursor steps past.
pub static HEADINGS: [usize; GROUPS_SHOWN] = headings();

const fn headings() -> [usize; GROUPS_SHOWN] {
    let mut headings = [0; GROUPS_SHOWN];
    let (mut found, mut at) = (0, 0);
    while at < LIST_ROWS {
        if let ListRow::Heading(_) = LIST[at] {
            headings[found] = at;
            found += 1;
        }
        at += 1;
    }
    headings
}

/// Whether what `entry` requires sits on the row above it.
pub fn is_under_its_need(entry: &Entry) -> bool {
    let Some(need) = entry.need() else { return false };
    let is_pair = |pair: &[ListRow]| match (pair[0].setting(), pair[1].setting()) {
        (Some(above), Some(row)) => above.entry.key == need.key && row.entry.key == entry.key,
        _ => false,
    };
    LIST.windows(2).any(is_pair)
}

/// The setting on list row `row`, or below its heading.
pub fn setting_at(row: usize) -> PageRow {
    let below = LIST.iter().skip(row.min(LIST_ROWS - 1)).find_map(|line| line.setting());
    below.unwrap_or(PAGE[PAGE_ROWS - 1])
}
