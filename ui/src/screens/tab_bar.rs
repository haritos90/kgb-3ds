//! The tabs along the bottom of the touch screen.

use super::BOTTOM;
use super::button::Tint;
use super::ink;
use super::parts::{Rect, rect};
use super::writing::clip;
use crate::canvas::Canvas;
use crate::font::Cut;
use crate::lang::Label;
use crate::model::{BottomScreen, Flowing, Held, Key, Tab, Touch};
use crate::text::Text;

pub(super) const TABS: Rect = rect(0, 202, BOTTOM.0, 38);
/// A tab's icon, and its label's baseline and top.
const TAB_ICON: i32 = 16;
const TAB_ICON_TOP: i32 = 206;
const TAB_LABEL_BASELINE: i32 = 234;
const TAB_LABEL_TOP: i32 = 225;
/// Half the widest row of the open tab's mark.
const MARK_HALF: i32 = 4;
/// The mark's rows, narrowing downwards.
const MARK_ROWS: i32 = 4;
/// The moving signs stay clear of mark and label.
const FLOW_TOP: i32 = TABS.y + MARK_ROWS + 1;
const FLOW_BOTTOM: i32 = i32::midpoint(TAB_ICON_TOP + TAB_ICON, TAB_LABEL_TOP);
const FLOW_HEIGHT: i32 = FLOW_BOTTOM - FLOW_TOP;
/// Pixels the arrows move each step.
const FLOW_STEP: i32 = 2;
/// Room kept between a label and its slot's sides.
const LABEL_INSET: i32 = 2;

/// Where tab `tab` sits on the bar.
fn place(tab: Tab) -> usize {
    Tab::ALL.iter().position(|each| *each == tab).unwrap_or_default()
}

/// Tab `i`'s slot; the first ones take spare pixels.
fn slot(i: usize) -> Rect {
    let (i, count) = (i as i32, Tab::ALL.len() as i32);
    let (each, spare) = (TABS.w / count, TABS.w % count);
    rect(TABS.x + each * i + i.min(spare), TABS.y, each + i32::from(i < spare), TABS.h)
}

/// A tab's icon and label.
fn face(tab: Tab) -> (&'static [ink::Shape], Label) {
    match tab {
        Tab::Home => (ink::HOME, Label::TabHome),
        Tab::Activity => (ink::ACTIVITY, Label::TabActivity),
        Tab::Titles => (ink::TITLES, Label::TabTitles),
        Tab::Files => (ink::FOLDER, Label::TabFiles),
        Tab::Music => (ink::NOTES, Label::TabMusic),
        Tab::Store => (ink::STORE, Label::TabStore),
        Tab::System => (ink::SYSTEM, Label::TabSystem),
    }
}

/// Where `tab`'s moving sign draws, clear of mark and label.
fn flow_box(tab: Tab) -> Rect {
    let slot = slot(place(tab));
    rect(slot.x + (slot.w - TAB_ICON) / 2, FLOW_TOP, TAB_ICON, FLOW_HEIGHT)
}

/// Lit when touched, or when L or R opens it.
fn is_lit(canvas: &mut Canvas, i: usize, on: Tab) -> bool {
    let (count, open) = (Tab::ALL.len(), place(on));
    let opener = match i {
        _ if i == (open + count - 1) % count => Some(Key::L),
        _ if i == (open + 1) % count => Some(Key::R),
        _ => None,
    };
    let (tab, slot) = (Tab::ALL[i], slot(i));
    let answers = |held: Held| held == Held::Tab(tab) || opener.is_some_and(|key| held == Held::Key(key));
    canvas.lights_by(answers, slot.x, slot.y, slot.w, slot.h)
}

/// Tab `i`'s fill, ink, and its moving sign's ink.
fn colours(canvas: &mut Canvas, i: usize, on: Tab) -> (u32, u32, u32) {
    let colors = canvas.palette;
    if is_lit(canvas, i, on) {
        let (fill, ink) = Tint::Held.fill_ink(colors);
        (fill, ink, ink)
    } else if Tab::ALL[i] == on {
        (colors.open_tab, colors.open_tab_text, colors.activity_flow)
    } else {
        (colors.bar, colors.muted_text, colors.activity_flow)
    }
}

pub(super) fn draw(canvas: &mut Canvas, on: Tab, flow: Option<Flowing>) {
    let colors = canvas.palette;
    canvas.rect(TABS.x, TABS.y, TABS.w, TABS.h, colors.bar);
    let jobs = flow.filter(|flow| flow.has_jobs).map(|flow| flow.steps);
    let song = flow.filter(|flow| flow.has_song).map(|flow| flow.steps);
    for (i, tab) in Tab::ALL.iter().enumerate() {
        let (shape, label) = face(*tab);
        let slot = slot(i);
        let (fill, ink, moving) = colours(canvas, i, on);
        canvas.rect(slot.x, slot.y, slot.w, slot.h, fill);
        match (*tab, jobs, song) {
            (Tab::Activity, Some(steps), _) => arrows(canvas, steps, moving),
            (Tab::Music, _, Some(steps)) => dance(canvas, steps, moving),
            _ => ink::icon(canvas, shape, slot.x + (slot.w - TAB_ICON) / 2, TAB_ICON_TOP, TAB_ICON, ink),
        }
        let text = canvas.label(label);
        let face = if Text::Detail.width(text) <= slot.w - LABEL_INSET { Text::Detail } else { Text::Tiny };
        let text = clip(face, text, slot.w - LABEL_INSET, Cut::End);
        canvas.text_center(face.inked(ink), slot.x + slot.w / 2, TAB_LABEL_BASELINE, &text);
        if *tab == on {
            mark(canvas, slot, ink);
        }
    }
}

/// A small triangle pointing down from the open tab's top.
fn mark(canvas: &mut Canvas, slot: Rect, ink: u32) {
    let middle = slot.x + slot.w / 2;
    for i in 0..MARK_ROWS {
        canvas.rect(middle - MARK_HALF + i, slot.y + i, 2 * (MARK_HALF - i) + 1, 1, ink);
    }
}

/// Up flows up, down flows down; each wraps round.
fn arrows(canvas: &mut Canvas, steps: u32, ink: u32) {
    let at = flow_box(Tab::Activity);
    let shift = (steps % FLOW_HEIGHT as u32) as i32 * FLOW_STEP % FLOW_HEIGHT;
    canvas.clipped(at.x, at.y, at.w, at.h, |canvas| {
        for lap in [0, FLOW_HEIGHT] {
            ink::icon(canvas, ink::ACTIVITY_UP, at.x, TAB_ICON_TOP - shift + lap, TAB_ICON, ink);
            ink::icon(canvas, ink::ACTIVITY_DOWN, at.x, TAB_ICON_TOP + shift - lap, TAB_ICON, ink);
        }
    });
}

/// The Music note hops while a song plays.
fn dance(canvas: &mut Canvas, steps: u32, ink: u32) {
    let at = flow_box(Tab::Music);
    let pose = ink::NOTES_DANCE[(steps as usize) % ink::NOTES_DANCE.len()];
    ink::icon(canvas, pose, at.x, at.y, TAB_ICON, ink);
}

/// Repaints the moving signs alone; the tabs show uncovered.
pub(super) fn redraw_flow(canvas: &mut Canvas, bottom_screen: &BottomScreen) {
    let flow = bottom_screen.flow;
    let activity = place(Tab::Activity);
    let (fill, ink, moving) = colours(canvas, activity, bottom_screen.tab);
    let at = flow_box(Tab::Activity);
    canvas.rect(at.x, at.y, at.w, at.h, fill);
    match flow.filter(|flow| flow.has_jobs) {
        Some(flow) => arrows(canvas, flow.steps, moving),
        None => ink::icon(canvas, ink::ACTIVITY, at.x, TAB_ICON_TOP, TAB_ICON, ink),
    }
    let (fill, ink, moving) = colours(canvas, place(Tab::Music), bottom_screen.tab);
    let at = flow_box(Tab::Music);
    canvas.rect(at.x, at.y, at.w, at.h, fill);
    match flow.filter(|flow| flow.has_song) {
        Some(flow) => dance(canvas, flow.steps, moving),
        None => ink::icon(canvas, ink::NOTES, at.x, TAB_ICON_TOP, TAB_ICON, ink),
    }
}

/// The tab under a tap.
pub(super) fn hit(x: i32, y: i32) -> Option<Touch> {
    Tab::ALL.iter().enumerate().find(|(i, _)| slot(*i).has(x, y)).map(|(_, tab)| Touch::Tab(*tab))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::pack;
    use crate::palette::{Theme, ThemePalette};

    #[test]
    fn slots_fill_the_bar_the_first_a_pixel_wider() {
        let slots: Vec<Rect> = (0..Tab::ALL.len()).map(slot).collect();
        assert_eq!(slots.iter().map(|slot| slot.w).collect::<Vec<_>>(), [46, 46, 46, 46, 46, 45, 45]);
        assert_eq!((slots[0].x, slots[Tab::ALL.len() - 1].right()), (TABS.x, TABS.right()));
        assert!(slots.windows(2).all(|pair| pair[0].right() == pair[1].x));
    }

    #[test]
    fn the_arrows_flow_between_the_border_and_the_label() {
        assert_eq!(TAB_LABEL_TOP, TAB_LABEL_BASELINE - i32::from(Text::Detail.face().glyph('A').top));
        let at = flow_box(Tab::Activity);
        assert_eq!((at.x, at.y, at.w, at.h), (61, 207, 16, 16));
        assert!(at.y > TABS.y + MARK_ROWS);
        assert!(TAB_ICON_TOP + TAB_ICON < at.y + at.h && at.y + at.h < TAB_LABEL_TOP);
        let slot = slot(place(Tab::Activity));
        assert!(slot.x < at.x && at.right() < slot.right());
    }

    #[test]
    fn the_arrows_stay_clear_of_the_open_tab_mark() {
        let (slot, at) = (slot(place(Tab::Activity)), flow_box(Tab::Activity));
        let gap_row = TABS.y + MARK_ROWS;
        for theme in Theme::ALL {
            let colors = theme.palette();
            let fill = pack(colors.open_tab);
            let mut resting = Canvas::new(BOTTOM.0, BOTTOM.1);
            resting.set_palette(colors);
            draw(&mut resting, Tab::Activity, None);
            for steps in 0..FLOW_HEIGHT as u32 {
                let mut only = Canvas::new(BOTTOM.0, BOTTOM.1);
                only.set_palette(colors);
                only.clear(colors.open_tab);
                arrows(&mut only, steps, colors.activity_flow);
                let drawn = (at.y..at.bottom()).any(|y| (at.x..at.right()).any(|x| only.pixel(x, y) != fill));
                assert!(drawn, "{theme:?} step {steps}: arrows drew nothing");
                for y in TABS.y..=gap_row {
                    for x in slot.x..slot.right() {
                        assert_eq!(only.pixel(x, y), fill, "{theme:?} step {steps} ({x}, {y})");
                    }
                }
                let mut full = Canvas::new(BOTTOM.0, BOTTOM.1);
                full.set_palette(colors);
                draw(&mut full, Tab::Activity, Some(Flowing::jobs(steps)));
                for x in slot.x..slot.right() {
                    for y in TABS.y..gap_row {
                        assert_eq!(full.pixel(x, y), resting.pixel(x, y), "{theme:?} step {steps} ({x}, {y})");
                    }
                    assert_eq!(full.pixel(x, gap_row), fill, "{theme:?} step {steps} gap ({x}, {gap_row})");
                }
            }
        }
    }

    #[test]
    fn the_music_note_dances_between_the_border_and_the_label() {
        let at = flow_box(Tab::Music);
        assert_eq!((at.x, at.y, at.w, at.h), (199, 207, 16, 16));
        assert!(at.y > TABS.y + MARK_ROWS);
        assert!(TAB_ICON_TOP + TAB_ICON < at.y + at.h && at.y + at.h < TAB_LABEL_TOP);
        let slot = slot(place(Tab::Music));
        assert!(slot.x < at.x && at.right() < slot.right());
    }

    #[test]
    fn the_music_note_stays_clear_of_the_open_tab_mark() {
        let (slot, at) = (slot(place(Tab::Music)), flow_box(Tab::Music));
        let gap_row = TABS.y + MARK_ROWS;
        for theme in Theme::ALL {
            let colors = theme.palette();
            let fill = pack(colors.open_tab);
            let mut resting = Canvas::new(BOTTOM.0, BOTTOM.1);
            resting.set_palette(colors);
            draw(&mut resting, Tab::Music, None);
            let mut seen = Vec::new();
            for steps in 0..ink::NOTES_DANCE.len() as u32 {
                let mut only = Canvas::new(BOTTOM.0, BOTTOM.1);
                only.set_palette(colors);
                only.clear(colors.open_tab);
                dance(&mut only, steps, colors.activity_flow);
                let view = &only;
                let frame: Vec<u16> =
                    (at.y..at.bottom()).flat_map(|y| (at.x..at.right()).map(move |x| view.pixel(x, y))).collect();
                assert!(frame.iter().any(|pixel| *pixel != fill), "{theme:?} step {steps}: note drew nothing");
                assert!(!seen.contains(&frame), "{theme:?} step {steps}: pose repeats an earlier frame");
                seen.push(frame);
                for y in TABS.y..TABS.bottom() {
                    for x in slot.x..slot.right() {
                        if !at.has(x, y) {
                            assert_eq!(only.pixel(x, y), fill, "{theme:?} step {steps} outside ({x}, {y})");
                        }
                    }
                }
                let mut full = Canvas::new(BOTTOM.0, BOTTOM.1);
                full.set_palette(colors);
                draw(&mut full, Tab::Music, Some(Flowing::song(steps)));
                for x in slot.x..slot.right() {
                    for y in TABS.y..gap_row {
                        assert_eq!(full.pixel(x, y), resting.pixel(x, y), "{theme:?} step {steps} ({x}, {y})");
                    }
                    assert_eq!(full.pixel(x, gap_row), fill, "{theme:?} step {steps} gap ({x}, {gap_row})");
                }
            }
        }
    }
}
