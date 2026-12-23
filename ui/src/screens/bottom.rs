//! The touch screen: pages of one shape, layers over them.

use super::BOTTOM;
use super::page::{self, Frame, Layer, Page};
use super::parts::Rect;
use super::rows::Scroller;
use super::{clocks, picker, prompt, tab_bar};
use crate::canvas::Canvas;
use crate::lang::Locale;
use crate::model::{Bottom, BottomScreen, Touch};
use crate::slide::Rows;

/// The page a body shows; the one match over `Bottom`.
fn page_of(body: &Bottom) -> &dyn Page {
    match body {
        Bottom::Home(h) => h,
        Bottom::FilePanel(file_panel) => file_panel,
        Bottom::TitlePanel(title_panel) => title_panel,
        Bottom::TicketPanel(ticket_panel) => ticket_panel,
        Bottom::JobPanel(job_panel) => job_panel,
        Bottom::Grid(grid) => grid,
        Bottom::Properties(properties) => properties,
        Bottom::Picture(picture_controls) => picture_controls,
        Bottom::Pager(pager) => pager,
        Bottom::Menu(menu) => menu,
        Bottom::Notice(n) => n,
        Bottom::Log(log_page) => log_page,
        Bottom::Pad(pad) => pad,
        Bottom::Clocks(clock_page) => clock_page,
        Bottom::Unlock(unlock) => unlock,
        Bottom::Reader(n) => n,
        Bottom::Setup(setup_answers) => setup_answers,
        Bottom::Qr(code) => code,
        Bottom::Shot(shot_screen) => shot_screen,
        Bottom::Scan(scan_card) => scan_card,
        Bottom::Keyboard(keyboard) => keyboard,
        Bottom::Player(player) => player,
        Bottom::StorePanel(store_panel) => store_panel,
        Bottom::AddedStore(added_panel) => &**added_panel,
    }
}

/// The page, its values, the tabs, a sheet, a prompt.
pub fn draw_bottom(canvas: &mut Canvas, bottom_screen: &BottomScreen) {
    canvas.holding(bottom_screen.held, |canvas| layers(canvas, bottom_screen));
}

/// Each layer over the page; only the uppermost lights.
fn layers(canvas: &mut Canvas, bottom_screen: &BottomScreen) {
    let colors = canvas.palette;
    canvas.clear(colors.surface);
    let page = page_of(&bottom_screen.body);
    let (layer, is_asked) = (page.layer(), bottom_screen.prompt.is_some());
    canvas.covered(layer.is_some() || is_asked, |canvas| page::draw(canvas, page, bottom_screen.flow));
    canvas.covered(is_asked, |canvas| {
        if let Some(Layer::Values { picker, .. }) = layer {
            picker::draw(canvas, picker);
        }
        if page.frame() == Frame::Tabs {
            tab_bar::draw(canvas, bottom_screen.tab, bottom_screen.flow);
        }
        if let Some(Layer::Clock(sheet)) = layer {
            clocks::sheet(canvas, sheet);
        }
    });
    if let Some(prompt) = &bottom_screen.prompt {
        prompt::draw(canvas, prompt);
    }
}

/// Whether the tabs show uncovered.
pub(super) fn has_open_tabs(bottom_screen: &BottomScreen) -> bool {
    let page = page_of(&bottom_screen.body);
    page.frame() == Frame::Tabs && !matches!(page.layer(), Some(Layer::Clock(_))) && bottom_screen.prompt.is_none()
}

/// Rows a tab slide keeps in place: the uncovered tabs.
pub fn slide_kept(bottom_screen: &BottomScreen) -> Rows {
    let tabs = Rows { top: tab_bar::TABS.y, bottom: BOTTOM.1 };
    if has_open_tabs(bottom_screen) { tabs } else { Rows::NONE }
}

/// What a tap on the bottom screen stands for.
pub fn hit(bottom_screen: &BottomScreen, locale: Locale, x: i32, y: i32) -> Option<Touch> {
    if let Some(prompt) = &bottom_screen.prompt {
        return prompt::hit(prompt, x, y);
    }
    let page = page_of(&bottom_screen.body);
    let layer = page.layer();
    if let Some(Layer::Clock(sheet)) = layer {
        return clocks::sheet_hit(sheet, x, y);
    }
    let modal = match layer {
        Some(Layer::Values { picker, is_modal: true }) => Some(picker),
        _ => None,
    };
    if let Some(flip) = page.switch(x, y).filter(|_| modal.is_none()) {
        return Some(flip);
    }
    if let Some(list) = scroller(bottom_screen).filter(|list| list.reach().is_some_and(|reach| reach.has(x, y))) {
        return Some(Touch::Scroll(list.offset_at(x, y)));
    }
    if let Some(picker) = modal {
        return picker::hit(picker, x, y);
    }
    if let Some(tab) = tab_bar::hit(x, y).filter(|_| page.frame() == Frame::Tabs) {
        return Some(tab);
    }
    if let Some(Layer::Values { picker, .. }) = layer {
        return picker::hit(picker, x, y);
    }
    page::hit(page, locale, x, y)
}

/// The list a finger scrolls: open values, or the page's.
pub(super) fn scroller(bottom_screen: &BottomScreen) -> Option<Scroller> {
    let page = page_of(&bottom_screen.body);
    match page.layer() {
        _ if bottom_screen.prompt.is_some() => None,
        Some(Layer::Clock(_)) => None,
        Some(Layer::Values { picker, is_modal: true }) => picker::scroller(picker),
        _ => page.scroller(),
    }
}

/// Where a drag moves a picture, if it can.
pub(super) fn pan_area(bottom_screen: &BottomScreen) -> Option<Rect> {
    page_of(&bottom_screen.body).pan_area().filter(|_| bottom_screen.prompt.is_none())
}

#[cfg(test)]
mod tests {
    use super::super::button;
    use super::super::controls::actions;
    use super::super::parts::Rect;
    use super::super::rows::{MENU_LIST, Rows};
    use super::*;
    use crate::model::{Command, Key};

    fn placed(list: &[(Key, &str)]) -> Vec<(Key, String, Rect)> {
        let list: Vec<Command> = list.iter().map(|(key, text)| Command::new(*key, *text)).collect();
        let placed: Vec<(Key, String, Rect)> =
            actions(&list).into_iter().map(|button| (button.key, button.label.into_owned(), button.area)).collect();
        assert_eq!((placed[0].2.x, placed[placed.len() - 1].2.right()), (8, 312));
        for pair in placed.windows(2) {
            assert_eq!(pair[1].2.x - pair[0].2.right(), 6);
        }
        for (key, label, rect) in &placed {
            assert_eq!((rect.y, rect.h), (158, 34));
            assert!(rect.w >= button::width(*key, label) + 20, "{label}");
        }
        placed
    }

    #[test]
    fn sample_actions_keep_whole_labels() {
        let rows: [&[(Key, &str)]; 4] = [
            &[(Key::A, "Install"), (Key::X, "Delete"), (Key::Y, "Install + delete")],
            &[(Key::A, "Launch"), (Key::X, "Uninstall"), (Key::Y, "Sort")],
            &[(Key::X, "Cancel"), (Key::Y, "Cancel all")],
            &[(Key::A, "Install")],
        ];
        for row in rows {
            let labels: Vec<String> = placed(row).into_iter().map(|button| button.1).collect();
            assert_eq!(labels, row.iter().map(|button| button.1).collect::<Vec<&str>>());
        }
        assert!(actions(&[]).is_empty());
    }

    #[test]
    fn crowded_actions_shorten_the_widest_label() {
        let row = placed(&[(Key::A, "Install"), (Key::Select, "Install and delete afterwards"), (Key::Y, "Sort")]);
        assert_eq!((row[0].1.as_str(), row[2].1.as_str()), ("Install", "Sort"));
        assert!(row[1].1.starts_with("Install a") && row[1].1.ends_with('…'), "{}", row[1].1);
    }

    #[test]
    fn lists_end_above_what_follows() {
        let end = |rows: Rows| rows.area().y + rows.area().h;
        assert!(end(MENU_LIST) <= tab_bar::TABS.y && 158 + 34 <= tab_bar::TABS.y);
    }
}
