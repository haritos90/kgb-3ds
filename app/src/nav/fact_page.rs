//! A page of facts: its rows above, its pager below.

use ui::Label;
use ui::model::{Bottom, FactGroup, FactPage, FactRow, FileKind, Icon, List, Pager, Pair, Tone, Top, Window};
use ui::screens::{PROPERTY_ROWS, PROPERTY_WINDOW, fact_column};

use super::Keys;
use crate::language;

/// Where a value is missing.
pub const NONE: &str = "—";

/// Whose facts they are, as the pager's card says.
#[derive(Default)]
pub struct Head {
    pub name: String,
    pub detail: String,
    pub icon: Option<Icon>,
}

pub fn fact(label: Label, value: impl Into<String>) -> Pair {
    Pair::new(language::string(label), value.into())
}

pub fn group(heading: Label, facts: Vec<Pair>) -> FactGroup {
    FactGroup { heading: language::string(heading), facts, ..FactGroup::default() }
}

/// The same, each fact in its tone.
pub fn toned_group(heading: Label, facts: Vec<(Pair, Tone)>) -> FactGroup {
    let of = |(at, (_, tone)): (usize, &(Pair, Tone))| (*tone != Tone::Plain).then_some((at, *tone));
    let toned = facts.iter().enumerate().filter_map(of).collect();
    FactGroup { toned, ..group(heading, facts.into_iter().map(|(fact, _)| fact).collect()) }
}

/// Up and Down step rows, Left and Right pages.
pub fn scrolled(offset: i32, keys: &Keys, window: Window, total: usize) -> i32 {
    let by = keys.up_down + keys.side * window.rows as i32;
    if by == 0 {
        return keys.scroll.map_or(offset, |to| window.clamp(to, total));
    }
    moved(offset, by, window, total)
}

/// `offset` moved `by` rows, onto a whole one.
pub fn moved(offset: i32, by: i32, window: Window, total: usize) -> i32 {
    let near = (window.clamp(offset, total) + window.pitch / 2) / window.pitch * window.pitch;
    window.clamp(if by == 0 { offset } else { near + by * window.pitch }, total)
}

/// The rows in view, `offset` pixels down.
pub fn top(rows: &[FactRow], offset: i32) -> Top {
    let (total, value_left) = (rows.len(), fact_column(rows.iter().filter_map(FactRow::label)));
    let offset = PROPERTY_WINDOW.clamp(offset, total);
    let touched = PROPERTY_WINDOW.touched(offset, total);
    let rows = List { first: touched.start, rows: rows[touched].to_vec(), cursor: None, total };
    Top::Properties(FactPage { rows, shift: PROPERTY_WINDOW.shift(offset), value_left })
}

/// The pager of `total` rows, `offset` pixels down.
pub fn bottom(head: Head, offset: i32, total: usize) -> Bottom {
    let offset = PROPERTY_WINDOW.clamp(offset, total);
    let first = PROPERTY_WINDOW.first(offset);
    Bottom::Pager(Pager {
        head: language::string(Label::HeadProperties),
        name: head.name,
        detail: head.detail,
        icon: head.icon,
        kind: FileKind::Package,
        window: PROPERTY_WINDOW,
        first,
        shown: total.saturating_sub(first).min(PROPERTY_ROWS),
        total,
        shift: PROPERTY_WINDOW.shift(offset),
        header: None,
    })
}
