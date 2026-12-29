//! The first tab's touch screen, and the full-screen QR code.

use super::BOTTOM;
use super::button::{self, Button, LOW_CONTROL_HEIGHT};
use super::controls;
use super::header::BACK;
use super::jobs;
use super::measure::{BUTTON_GAP, CARD_WIDTH, COLUMN_GAP, MARGIN, TIGHT_GAP};
use super::page::{self, Frame, Layer, Page, Shape};
use super::parts::{Rect, qr, rect};
use super::rows::Scroller;
use super::writing::{middle_baseline, put_right, squeeze};
use crate::canvas::Canvas;
use crate::lang::{Label, Language, Locale};
use crate::model::controls::home;
use crate::model::{Binding, Held, HomeControls, Key, QrCode, Touch};
use crate::text::Text;

/// The server's buttons under the hinge, over the jobs.
const SERVER_ROW: Rect = rect(MARGIN, 3, CARD_WIDTH, LOW_CONTROL_HEIGHT);
/// The selected job's buttons, then what all jobs have left.
const JOB_ROW: Rect = rect(MARGIN, 168, CARD_WIDTH, LOW_CONTROL_HEIGHT);
const OPTIONS: Rect = rect(JOB_ROW.x, JOB_ROW.y, 64, JOB_ROW.h);
const WHEN_DONE: Rect = rect(OPTIONS.right() + BUTTON_GAP, JOB_ROW.y, 86, JOB_ROW.h);
const SUMMARY_LEFT: i32 = WHEN_DONE.right() + COLUMN_GAP;
/// It ends where the server's buttons do.
const SUMMARY_RIGHT: i32 = SERVER_ROW.right();
/// A button's label to its ends, and the least width.
const LABEL_ENDS: i32 = 8;
const LEAST_WIDTH: i32 = 38;
/// The code beside the back button; its border, in modules.
const CODE_LEFT: i32 = 60;
const CODE_QUIET: i32 = 4;

/// Widths for the row's labels, the spare shared evenly.
fn widths(language: Language) -> Vec<i32> {
    let natural = |label: Label| (Text::Fine.width(language.text(label)) + LABEL_ENDS).max(LEAST_WIDTH);
    // Stop and Start take one width, so nothing moves.
    let server = natural(home::STOP.label).max(natural(home::START.label));
    let mut widths: Vec<i32> = [server].into_iter().chain(home::ROW.iter().map(|each| natural(each.label))).collect();
    let count = widths.len() as i32;
    let room = SERVER_ROW.w - TIGHT_GAP * (count - 1);
    squeeze(&mut widths, room);
    let spare = room - widths.iter().sum::<i32>();
    widths.iter_mut().zip(0..).for_each(|(w, i)| *w += spare / count + i32::from(i < spare % count));
    widths
}

fn server_buttons(
    (stops_server, is_online, is_serving): (bool, bool, bool),
    language: Language,
) -> Vec<Button<'static>> {
    let server = if stops_server { home::STOP } else { home::START };
    let mut x = SERVER_ROW.x;
    let place = |(binding, w): (&Binding, i32)| {
        let area = rect(x, SERVER_ROW.y, w, SERVER_ROW.h);
        x = area.right() + TIGHT_GAP;
        // A link needs Wi-Fi, a code the server.
        let is_enabled = match binding.key {
            key if key == home::REMOTE.key => is_online,
            key if key == home::QR.key => is_serving,
            _ => true,
        };
        controls::plain_at(binding.key, language.text(binding.label), area).enabled(is_enabled)
    };
    [server].iter().chain(&home::ROW).zip(widths(language)).map(place).collect()
}

impl HomeControls {
    /// What the server's row shows.
    fn server(&self) -> (bool, bool, bool) {
        (self.stops_server, self.is_online, self.is_serving)
    }
}

/// Where two models of the tab differ.
fn changed(before: &HomeControls, after: &HomeControls) -> Vec<Rect> {
    let mut areas = jobs::changed(&before.jobs, &after.jobs);
    let is_server_same = before.server() == after.server();
    areas.extend((!is_server_same).then_some(SERVER_ROW));
    let row = |h: &HomeControls| (h.has_options, h.when_done.clone(), h.summary.clone());
    areas.extend((row(before) != row(after)).then_some(JOB_ROW));
    areas
}

/// Draws what differs, unless values lie over the tab.
pub(super) fn redraw(canvas: &mut Canvas, before: &HomeControls, after: &HomeControls) -> bool {
    if before.picker.is_some() || after.picker.is_some() {
        return false;
    }
    let background = canvas.palette.surface;
    for area in changed(before, after) {
        canvas.clipped(area.x, area.y, area.w, area.h, |canvas| {
            canvas.rect(area.x, area.y, area.w, area.h, background);
            page::draw(canvas, after, None);
        });
    }
    true
}

impl Page for HomeControls {
    fn shape(&self, Locale { language, .. }: Locale) -> Shape<'_> {
        let mut controls = server_buttons(self.server(), language);
        let options = controls::plain_at(home::OPTIONS.key, language.text(home::OPTIONS.label), OPTIONS);
        controls.push(options.enabled(self.has_options));
        Shape::new(None, controls)
    }

    /// The jobs, then what follows them and when.
    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        jobs::draw(canvas, &self.jobs);
        let planned = &self.when_done;
        let is_lit = planned.is_enabled
            && canvas.lights_by(|held| held == Held::WhenDone, WHEN_DONE.x, WHEN_DONE.y, WHEN_DONE.w, WHEN_DONE.h);
        let texts = (canvas.label(Label::ControlWhenDone), planned.value.as_str());
        button::valued(canvas, texts, WHEN_DONE, (planned.is_set || is_lit, planned.is_enabled));
        let base = middle_baseline(Text::Caption, JOB_ROW.y, JOB_ROW.h);
        put_right(canvas, Text::Caption, SUMMARY_RIGHT, base, SUMMARY_RIGHT - SUMMARY_LEFT, &self.summary);
    }

    fn touch(&self, _: Language, x: i32, y: i32) -> Option<Touch> {
        let when_done = (self.when_done.is_enabled && WHEN_DONE.has(x, y)).then_some(Touch::WhenDone);
        when_done.or_else(|| jobs::hit(&self.jobs, x, y))
    }

    fn scroller(&self) -> Option<Scroller> {
        jobs::scroller(&self.jobs)
    }

    /// The values of When done; the dimmed tabs still answer.
    fn layer(&self) -> Option<Layer<'_>> {
        self.picker.as_ref().map(|picker| Layer::Values { picker, is_modal: false })
    }
}

/// The full-screen code; any tap or key closes it.
impl Page for QrCode {
    fn shape(&self, _: Locale) -> Shape<'_> {
        Shape::new(None, vec![Button::back(BACK)])
    }

    #[optimize(size)]
    fn body(&self, canvas: &mut Canvas, _: &Shape) {
        qr(canvas, rect(CODE_LEFT, 0, BOTTOM.0 - CODE_LEFT, BOTTOM.1), 0, CODE_QUIET, &self.link, true);
    }

    fn frame(&self) -> Frame {
        Frame::Whole
    }

    fn touch(&self, _: Language, _x: i32, _y: i32) -> Option<Touch> {
        Some(Touch::Key(Key::B))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screens::tab_bar::TABS;

    #[test]
    fn the_rows_and_the_list_stand_clear_of_each_other() {
        assert!(SERVER_ROW.bottom() < jobs::LIST.y && jobs::LIST.bottom() < JOB_ROW.y && JOB_ROW.bottom() < TABS.y);
    }

    #[test]
    fn the_server_row_is_filled_and_keeps_its_places_when_the_server_stops() {
        for language in Language::ALL.into_iter().chain([Language::PSEUDO]) {
            let areas = |stops| {
                server_buttons((stops, true, true), language).into_iter().map(|each| each.area).collect::<Vec<_>>()
            };
            let row = areas(true);
            assert_eq!(row, areas(false), "{language:?}");
            assert_eq!((row[0].x, row[row.len() - 1].right()), (SERVER_ROW.x, SERVER_ROW.right()), "{language:?}");
            assert!(row.windows(2).all(|pair| pair[1].x - pair[0].right() == TIGHT_GAP), "{language:?}");
        }
    }
}
