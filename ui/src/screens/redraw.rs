//! Only what changed: parts of a screen drawn alone.

use super::parts::{Rect, rect};
use super::{
    bottom, code, file_panel, files, home, home_top, job_list, job_panel, key_line, menu, playing, prompt, reader,
    status_bar, store_list, store_panel, tab_bar, ticket_list, title_list, title_panel, top,
};
use crate::canvas::Canvas;
use crate::model::{Bottom, BottomScreen, Flowing, Held, Prompt, Top, TopScreen};

/// An area that shows one part of a model.
pub(super) struct Part<T> {
    pub area: Rect,
    /// Whether two models show the same there.
    pub is_same: fn(&T, &T) -> bool,
    /// Draws all that a full draw puts in the area.
    pub draw: fn(&mut Canvas, &T),
}

/// Draws again each part that differs between the two.
pub(super) fn repaint<T>(canvas: &mut Canvas, parts: &[Part<T>], shown: &T, next: &T) {
    let background = canvas.palette.surface;
    for part in parts.iter().filter(|part| !(part.is_same)(shown, next)) {
        let rect = part.area;
        canvas.clipped(rect.x, rect.y, rect.w, rect.h, |canvas| {
            canvas.rect(rect.x, rect.y, rect.w, rect.h, background);
            (part.draw)(canvas, next);
        });
    }
}

/// Draws the whole screen, kept inside each area in turn.
fn within(canvas: &mut Canvas, areas: &[Rect], draw: impl Fn(&mut Canvas)) {
    areas.iter().for_each(|rect| canvas.clipped(rect.x, rect.y, rect.w, rect.h, &draw));
}

/// The smallest area holding both.
fn around(first: Rect, second: Rect) -> Rect {
    let (x, y) = (first.x.min(second.x), first.y.min(second.y));
    rect(x, y, first.right().max(second.right()) - x, first.bottom().max(second.bottom()) - y)
}

/// Areas of a list or of cards that alone changed.
fn changed_areas(shown: &Top, next: &Top) -> Option<Vec<Rect>> {
    match (shown, next) {
        (Top::Files(before), Top::Files(after)) => files::changed_files(before, after),
        (Top::Titles(before), Top::Titles(after)) => title_list::changed_titles(before, after),
        (Top::Tickets(before), Top::Tickets(after)) => ticket_list::changed_tickets(before, after),
        (Top::Store(before), Top::Store(after)) => store_list::changed_store(before, after),
        (Top::AddedStore(before), Top::AddedStore(after)) if before.store == after.store => {
            store_list::changed_store(&before.list, &after.list)
        }
        (Top::System(before), Top::System(after)) => top::changed_cards(before, after),
        _ => None,
    }
}

/// Draws the changes from `shown` to `next`, or returns false.
pub fn redraw_top(canvas: &mut Canvas, shown: &TopScreen, next: &TopScreen) -> bool {
    let mut is_drawn = false;
    let (before, after) = (shown.held.map(Held::Key), next.held.map(Held::Key));
    canvas.holding(after, |canvas| is_drawn = changed_top(canvas, shown, next));
    if is_drawn && before != after {
        canvas.relight([before, after], |canvas| top::draw_top(canvas, next));
    }
    is_drawn
}

/// Draws again what changed but the light, or returns false.
fn changed_top(canvas: &mut Canvas, shown: &TopScreen, next: &TopScreen) -> bool {
    if let (Top::Picture(before), Top::Picture(after)) = (&shown.body, &next.body) {
        // A picture shows neither the bar nor the hints.
        return before == after;
    }
    if let (Top::Scan(before), Top::Scan(after)) = (&shown.body, &next.body) {
        return before == after;
    }
    let is_body_drawn = shown.body == next.body
        || match (&shown.body, &next.body) {
            (Top::Log(before), Top::Log(after)) => top::redraw_log(canvas, before, after),
            (Top::Reader(before), Top::Reader(after)) => reader::redraw_top(canvas, before, after),
            (Top::Home(before), Top::Home(after)) if before.nand_pin.is_some() == after.nand_pin.is_some() => {
                repaint(canvas, home_top::parts(after), before, after);
                true
            }
            (Top::Code(before), Top::Code(after)) => {
                repaint(canvas, &code::PARTS, before, after);
                true
            }
            (Top::Jobs(before), Top::Jobs(after)) if job_list::is_same_frame(before, after) => {
                repaint(canvas, &job_list::PARTS, before, after);
                true
            }
            (Top::Playing(before), Top::Playing(after)) if playing::is_same_top_frame(before, after) => {
                repaint(canvas, &playing::TOP_PARTS, before, after);
                true
            }
            (before, after) => changed_areas(before, after).is_some_and(|areas| {
                within(canvas, &areas, |canvas| top::draw_top(canvas, next));
                true
            }),
        };
    if !is_body_drawn {
        return false;
    }
    if shown.status != next.status {
        status_bar::draw(canvas, &next.status);
    }
    let is_changed = (&shown.hints, shown.has_tabs, shown.screenshot) != (&next.hints, next.has_tabs, next.screenshot);
    if is_changed && key_line::has_key_line(&next.body) {
        key_line::hints(canvas, &next.hints, (next.has_tabs, next.screenshot));
    }
    true
}

/// Draws the changes from `shown` to `next`, or returns false.
pub fn redraw_bottom(canvas: &mut Canvas, shown: &BottomScreen, next: &BottomScreen) -> bool {
    let mut is_drawn = false;
    canvas.holding(next.held, |canvas| is_drawn = changed_bottom(canvas, shown, next));
    if is_drawn && shown.held != next.held {
        canvas.relight([shown.held, next.held], |canvas| bottom::draw_bottom(canvas, next));
    }
    is_drawn
}

/// Draws again what changed but the light, or returns false.
fn changed_bottom(canvas: &mut Canvas, shown: &BottomScreen, next: &BottomScreen) -> bool {
    if let (Some(before), Some(after)) = (&shown.prompt, &next.prompt) {
        return redraw_sheet(canvas, (shown, before), (next, after));
    }
    let is_still = (shown.tab, &shown.body, &shown.prompt) == (next.tab, &next.body, &next.prompt);
    let is_bare = shown.tab == next.tab && shown.prompt.is_none() && next.prompt.is_none();
    let mut mini_redrawn = false;
    let is_body_drawn = is_still
        || menu::redraw_menu(canvas, shown, next)
        || (is_bare
            && (redraw_body(canvas, &shown.body, &next.body)
                || redraw_chips(canvas, shown, next)
                || redraw_mini_player(canvas, shown, next, &mut mini_redrawn)));
    if !is_body_drawn {
        return false;
    }
    if shown.flow != next.flow && bottom::has_open_tabs(next) {
        let tab_flow = |flow: Option<Flowing>| {
            flow.map(|flow| (flow.has_jobs.then_some(flow.steps), flow.has_song.then_some(flow.steps)))
                .filter(|(jobs, song)| jobs.is_some() || song.is_some())
        };
        if tab_flow(shown.flow) != tab_flow(next.flow) {
            tab_bar::redraw_flow(canvas, next);
        }
        if !mini_redrawn
            && let Bottom::FilePanel(panel) = &next.body
            && file_panel::mini_player_flow_changes(panel, canvas.language, shown.flow, next.flow)
        {
            file_panel::redraw_mini_player(canvas, panel, next.flow);
        }
    }
    true
}

/// Music mini-player plaque that alone changed, drawn in its box.
fn redraw_mini_player(canvas: &mut Canvas, shown: &BottomScreen, next: &BottomScreen, redrawn: &mut bool) -> bool {
    let (Bottom::FilePanel(before), Bottom::FilePanel(after)) = (&shown.body, &next.body) else { return false };
    if !file_panel::is_same_music_frame(before, after) {
        return false;
    }
    file_panel::redraw_mini_player(canvas, after, next.flow);
    *redrawn = true;
    true
}

/// Filter chips that alone slid, drawn in their band.
fn redraw_chips(canvas: &mut Canvas, shown: &BottomScreen, next: &BottomScreen) -> bool {
    let is_slid = match (&shown.body, &next.body) {
        (Bottom::TitlePanel(before), Bottom::TitlePanel(after)) => title_panel::is_slid(before, after),
        (Bottom::StorePanel(before), Bottom::StorePanel(after)) => store_panel::is_slid(before, after),
        (Bottom::AddedStore(before), Bottom::AddedStore(after)) => {
            (&before.twin, &before.store) == (&after.twin, &after.store)
                && store_panel::is_slid(&before.panel, &after.panel)
        }
        _ => false,
    };
    if is_slid {
        within(canvas, &[title_panel::CHIP_BAND], |canvas| bottom::draw_bottom(canvas, next));
    }
    is_slid
}

/// Under a prompt the page waits; its card draws alone.
fn redraw_sheet(
    canvas: &mut Canvas,
    (shown, before): (&BottomScreen, &Prompt),
    (next, after): (&BottomScreen, &Prompt),
) -> bool {
    if before == after {
        return true;
    }
    let is_same_page = (shown.tab, &shown.body, shown.flow) == (next.tab, &next.body, next.flow);
    if is_same_page {
        within(canvas, &[around(prompt::card(before), prompt::card(after))], |canvas| {
            bottom::draw_bottom(canvas, next);
        });
    }
    is_same_page
}

/// A page whose parts alone changed, drawn part by part.
fn redraw_body(canvas: &mut Canvas, shown: &Bottom, next: &Bottom) -> bool {
    match (shown, next) {
        (Bottom::Home(before), Bottom::Home(after)) if home::is_same_home(before, after) => {
            repaint(canvas, &[home::DEVICES_PART], before, after);
            true
        }
        (Bottom::Reader(before), Bottom::Reader(after)) => reader::redraw_bottom(canvas, before, after),
        (Bottom::JobPanel(before), Bottom::JobPanel(after)) if job_panel::is_same_frame(before, after) => {
            repaint(canvas, &job_panel::PARTS, before, after);
            true
        }
        (Bottom::Player(before), Bottom::Player(after)) if playing::is_same_panel_frame(before, after) => {
            repaint(canvas, &playing::PANEL_PARTS, before, after);
            true
        }
        _ => false,
    }
}
