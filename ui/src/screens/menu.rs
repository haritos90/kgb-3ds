//! Menus: rows of the System, Settings and Debug pages.

use std::mem::discriminant;

use super::controls::actions;
use super::header::{self, Header};
use super::heading;
use super::ink;
use super::measure::{COLUMN_GAP, MARK_SIDE};
use super::page::{Head, Layer, Page, Shape};
use super::parts::{Rect, rect};
use super::pill::{self, CHIP_PADDING, TAG_HEIGHT, TAG_PADDING, VALUE_HEIGHT};
use super::rows::{MENU_LIST, Rows, Scroller};
use super::select::{self, Lit};
use super::writing::{clip, middle_baseline, path_ending, put_right};
use super::{MENU_ROWS, switch};
use crate::canvas::{Canvas, mix};
use crate::font::Cut;
use crate::lang::{Language, Locale};
use crate::model::{Bottom, BottomScreen, ClockPage, Menu, MenuRow, Opens, Tone, Touch};
use crate::text::Text;

/// Value and chevron insets from a row's right end.
const VALUE_INSET: i32 = 8;
const CHEVRON_INSET: i32 = 20;
const CHEVRON_ROOM: i32 = 28;
/// Where a row's name starts.
const NAME_LEFT: i32 = 14;
/// The selected row's value pill, inside the row's right end.
const PILL_INSET: i32 = 3;
/// A value's widest; a short name leaves it more.
const VALUE_ROOM: i32 = 170;
/// The widest a tagged value is drawn.
const TAG_ROOM: i32 = 120;

impl Page for Menu {
    /// The header with its note or button; the actions below.
    fn shape(&self, _: Locale) -> Shape<'_> {
        let head = match &self.header {
            Some(own) => {
                Head::with(Header::new(&self.title, "").back(self.has_back), header::button(own.key, &own.label))
            }
            None => Header::new(&self.title, &self.note).back(self.has_back).into(),
        };
        Shape::new(head, actions(&self.actions))
    }

    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        rows_in(canvas, self, menu_list(self));
    }

    fn switch(&self, x: i32, y: i32) -> Option<Touch> {
        switch_at(self, x, y)
    }

    fn touch(&self, _: Language, x: i32, y: i32) -> Option<Touch> {
        menu_list(self).hit(self.rows.rows.len(), self.shift, x, y).filter(|touch| is_open(self, *touch))
    }

    fn scroller(&self) -> Option<Scroller> {
        let list = menu_list(self);
        list.scroller(menu_offset(self, list), self.rows.total)
    }

    fn layer(&self) -> Option<Layer<'_>> {
        self.picker.as_ref().map(|picker| Layer::Values { picker, is_modal: true })
    }
}

/// The Clocks menu; its sheet lies over the tabs.
impl Page for ClockPage {
    fn shape(&self, locale: Locale) -> Shape<'_> {
        self.menu.shape(locale)
    }

    fn body(&self, canvas: &mut Canvas, shape: &Shape) {
        self.menu.body(canvas, shape);
    }

    fn switch(&self, x: i32, y: i32) -> Option<Touch> {
        self.menu.switch(x, y)
    }

    fn touch(&self, language: Language, x: i32, y: i32) -> Option<Touch> {
        self.menu.touch(language, x, y)
    }

    fn scroller(&self) -> Option<Scroller> {
        self.menu.scroller()
    }

    fn layer(&self) -> Option<Layer<'_>> {
        self.sheet.as_ref().map(Layer::Clock).or_else(|| self.menu.layer())
    }
}

/// Draws only a menu's rows when nothing else changed.
pub(super) fn redraw_menu(canvas: &mut Canvas, shown: &BottomScreen, next: &BottomScreen) -> bool {
    let (Some(before), Some(after)) = (bare_menu(shown), bare_menu(next)) else { return false };
    let is_same = shown.tab == next.tab
        && discriminant(&shown.body) == discriminant(&next.body)
        && (&before.title, &before.note, before.has_back) == (&after.title, &after.note, after.has_back)
        && (&before.actions, &before.header) == (&after.actions, &after.header);
    match (&before.picker, &after.picker) {
        (None, None) if is_same => {
            let list = menu_list(after);
            let rect = list.region();
            canvas.rect(rect.x, rect.y, rect.w, rect.h, canvas.palette.surface);
            rows_in(canvas, after, list);
            true
        }
        (Some(old), Some(new)) if is_same && (&before.rows, before.shift) == (&after.rows, after.shift) => {
            let is_same_card = old.title == new.title && old.options.len() == new.options.len();
            if is_same_card {
                super::picker::redraw_rows(canvas, new);
            }
            is_same_card
        }
        _ => false,
    }
}

/// A page's menu with no prompt or sheet over it.
fn bare_menu(bottom_screen: &BottomScreen) -> Option<&Menu> {
    let menu = match &bottom_screen.body {
        Bottom::Menu(menu) | Bottom::Clocks(ClockPage { menu, sheet: None }) => Some(menu),
        _ => None,
    };
    menu.filter(|_| bottom_screen.prompt.is_none())
}

/// How far a menu has scrolled, in pixels.
fn menu_offset(menu: &Menu, list: Rows) -> i32 {
    menu.rows.first as i32 * list.window().pitch + menu.shift
}

/// Buttons under a menu replace its last two rows.
fn menu_list(menu: &Menu) -> Rows {
    Rows { shown: if menu.actions.is_empty() { MENU_ROWS } else { MENU_ROWS - 2 }, ..MENU_LIST }
}

/// A switch row's track, inside the row's right end.
fn row_switch(rect: Rect) -> Rect {
    switch::track(rect, rect.right() - VALUE_INSET)
}

/// A row's switch under a tap, before the bar's reach.
fn switch_at(menu: &Menu, x: i32, y: i32) -> Option<Touch> {
    let Some(Touch::Row(i)) =
        menu_list(menu).hit(menu.rows.rows.len(), menu.shift, x, y).filter(|touch| is_open(menu, *touch))
    else {
        return None;
    };
    let rect = menu_list(menu).for_total(menu.rows.total).row(i, menu.shift);
    let is_switch = menu.rows.rows.get(i).is_some_and(|row| matches!(row.opens, Opens::Switch(_)));
    (is_switch && switch::reach(row_switch(rect), rect).has(x, y)).then_some(Touch::Switch(i))
}

/// Settings stand out; states stay small.
fn value_text(tone: Tone) -> Text {
    if matches!(tone, Tone::Accent | Tone::Plain) { Text::Value } else { Text::Detail }
}

/// False for a tap on a dimmed row.
fn is_open(menu: &Menu, touch: Touch) -> bool {
    !matches!(touch, Touch::Row(i) if menu.rows.rows.get(i).is_some_and(|row| !row.is_enabled || row.tone == Tone::Heading))
}

/// A label over the rows below, in the section style.
fn menu_heading(canvas: &mut Canvas, area: Rect, row: &MenuRow) {
    let place = rect(NAME_LEFT, area.y, area.right() - VALUE_INSET - NAME_LEFT, area.h);
    heading::noted(canvas, (place, VALUE_ROOM), &row.name, &row.value);
}

/// The bar and the rows, part rows clipped.
fn rows_in(canvas: &mut Canvas, menu: &Menu, list: Rows) {
    let total = menu.rows.total;
    if let Some(scroller) = list.scroller(menu_offset(menu, list), total) {
        scroller.draw(canvas);
    }
    let list = list.for_total(total);
    let area = list.area();
    let count = list.shown + usize::from(menu.shift > 0);
    canvas.clipped(area.x, area.y, area.w, area.h, |canvas| {
        for (i, row) in menu.rows.rows.iter().take(count).enumerate() {
            menu_row(canvas, list.row(i, menu.shift), row, menu.rows.cursor == Some(i));
        }
    });
}

/// One row: selection, value or its pill, name.
fn menu_row(canvas: &mut Canvas, rect: Rect, row: &MenuRow, is_selected: bool) {
    let (lit, is_open) = (is_selected.then_some(Lit::Row), row.is_enabled && row.tone != Tone::Heading);
    select::lit(canvas, (rect, lit), is_open, |canvas| row_inside(canvas, rect, row, is_selected));
}

/// A row's value or its pill, and its name.
fn row_inside(canvas: &mut Canvas, rect: Rect, row: &MenuRow, is_selected: bool) {
    let colors = canvas.palette;
    if row.tone == Tone::Heading {
        menu_heading(canvas, rect, row);
        return;
    }
    // A dimmed row fades as a dimmed action cell does.
    let fade =
        |color: u32| if row.is_enabled { color } else { mix(colors.surface, color, colors.disabled_choice_share) };
    let text = |color: u32| if row.is_enabled { color } else { fade(colors.muted_text) };
    // On a warning row the note takes the warning colour.
    let quiet = if row.tone == Tone::Warn { colors.tone(Tone::Warn) } else { colors.muted_text };
    let (base, note) =
        (middle_baseline(Text::Body, rect.y, rect.h), (!row.note.is_empty()).then_some(row.note.as_str()));
    // A greyed row drops its switch for the words.
    if let (Opens::Switch(switch), true) = (row.opens, row.is_enabled) {
        let track = row_switch(rect);
        switch::draw(canvas, track, switch.is_on, fade);
        let room = (NAME_LEFT, base, track.x - COLUMN_GAP);
        switch::label(canvas, room, (&row.name, note), switch.default, (text(colors.text), text(quiet)));
        return;
    }
    let ink = text(colors.tone(row.tone));
    let mut right = rect.right() - VALUE_INSET;
    if matches!(row.opens, Opens::Page | Opens::Value(_)) {
        let y = rect.y + (rect.h - MARK_SIDE) / 2;
        ink::icon(canvas, ink::NEXT, rect.right() - CHEVRON_INSET, y, MARK_SIDE, fade(colors.muted_text));
        right = rect.right() - CHEVRON_ROOM;
    }
    let is_used = row.opens == Opens::Value(true);
    if is_used {
        right -= MARK_SIDE;
        ink::icon(canvas, ink::CHECK, right, rect.y + (rect.h - MARK_SIDE) / 2, MARK_SIDE, colors.accent);
        right -= COLUMN_GAP;
    }
    right = match (row.opens, is_selected) {
        _ if row.value.is_empty() => right,
        (Opens::Page, _) => {
            // Beside a chevron the value is a tag.
            let named = (right - NAME_LEFT - Text::Body.width(&row.name) - COLUMN_GAP - TAG_PADDING).max(0);
            let room = if row.is_enabled { named.max(TAG_ROOM) } else { named };
            let value = clip(Text::Caption, &row.value, room, Cut::End);
            if value.is_empty() {
                right
            } else {
                let left = right - pill::tag_w(&value);
                let fill = if is_selected { colors.selected_tag } else { colors.tag };
                pill::tag(canvas, left, rect.y + (rect.h - TAG_HEIGHT) / 2, &value, ink, fade(fill));
                left - COLUMN_GAP
            }
        }
        (Opens::List, true) => pill(canvas, rect, &row.value) - COLUMN_GAP,
        (Opens::Folder, _) => {
            let text = value_text(row.tone);
            // The name keeps its room; a long path gives way.
            let room = (right - NAME_LEFT - Text::Body.width(&row.name) - COLUMN_GAP).min(VALUE_ROOM);
            let path = path_ending(text, &row.value, room);
            put_right(canvas, text.inked(ink), right, middle_baseline(text, rect.y, rect.h), VALUE_ROOM, &path)
                - COLUMN_GAP
        }
        _ => {
            let text = value_text(row.tone);
            // A dimmed row's reason gives way to its name.
            let named = (right - NAME_LEFT - Text::Body.width(&row.name) - COLUMN_GAP).max(0);
            let room = if row.is_enabled { named.max(VALUE_ROOM) } else { named.min(VALUE_ROOM) };
            put_right(canvas, text.inked(ink), right, middle_baseline(text, rect.y, rect.h), room, &row.value)
                - COLUMN_GAP
        }
    };
    let name = if is_used { colors.accent } else { text(colors.text) };
    switch::label(canvas, (NAME_LEFT, base, right), (&row.name, note), None, (name, text(quiet)));
}

/// The selected row's value, as a pill opening its list.
fn pill(canvas: &mut Canvas, area: Rect, value: &str) -> i32 {
    let colors = canvas.palette;
    let value = clip(Text::Compact, value, VALUE_ROOM, Cut::End);
    let w = Text::Compact.width(&value) + 3 * CHIP_PADDING + MARK_SIDE;
    let face = rect(area.right() - PILL_INSET - w, area.y + (area.h - VALUE_HEIGHT) / 2, w, VALUE_HEIGHT);
    let look = pill::Look::round(Text::Compact.inked(colors.on_chosen), colors.chosen).marked(ink::DOWN);
    pill::draw(canvas, face, &value, look);
    face.x
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::BOTTOM;

    #[test]
    fn disabled_page_row_skips_tag_when_long_name_leaves_no_room() {
        let row_with = |value: &str| {
            let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
            let row = MenuRow {
                name: "A very long disabled menu row title name".into(),
                value: value.into(),
                note: String::new(),
                tone: Tone::Muted,
                opens: Opens::Page,
                is_enabled: false,
            };
            menu_row(&mut canvas, MENU_LIST.row(0, 0), &row, false);
            canvas.pixels().to_vec()
        };
        assert!(row_with("3 backups") == row_with(""), "empty tag pill must not paint or clip title");
    }
}
