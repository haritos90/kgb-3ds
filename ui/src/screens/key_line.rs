//! The top screen's key line: keys, tabs and screenshot.

use super::TOP;
use super::keycap::{self, Cap};
use super::measure::{GROUP_GAP, HINT_BAR, MARGIN, TIGHT_GAP};
use super::writing::middle_baseline;
use crate::canvas::{Canvas, note_dropped};
use crate::lang::Label;
use crate::model::controls::TABS;
use crate::model::{Hint, Key, Top};
use crate::text::Text;

/// Release notes reach the bottom; vim's line replaces hints.
pub(super) fn has_key_line(body: &Top) -> bool {
    !matches!(body, Top::Reader(_)) && !matches!(body, Top::Editor(page) if page.vim.is_some())
}

fn hint_w(keys: &[Key], label: &str, is_chord: bool) -> i32 {
    let keys: i32 = if is_chord && keys.len() > 1 {
        keycap::chord_width(keys) + TIGHT_GAP
    } else {
        keys.iter().map(|key| keycap::width(*key) + TIGHT_GAP).sum()
    };
    if label.is_empty() { (keys - TIGHT_GAP).max(0) } else { keys + Text::Caption.width(label) }
}

/// A hint's keys and label, never lit.
fn hint(canvas: &mut Canvas, mut x: i32, (keys, label, is_chord): (&[Key], &str, bool)) {
    let (colors, bar) = (canvas.palette, HINT_BAR);
    let y = bar.y + (bar.h - keycap::HEIGHT) / 2;
    let base = Cap { fill: colors.bar_key, letter: colors.text };
    if is_chord && keys.len() > 1 {
        x = keycap::draw_chord(canvas, x, y, keys, base.for_chord(colors, keys)) + TIGHT_GAP;
    } else {
        for each in keys {
            x = keycap::draw(canvas, x, y, *each, base.for_key(colors, *each)) + TIGHT_GAP;
        }
    }
    canvas.text(Text::Caption, x, middle_baseline(Text::Caption, bar.y, bar.h), label);
}

/// A and B left; tabs and screenshot keys right.
pub(super) fn hints(canvas: &mut Canvas, hints: &[Hint], (tabs, shot): (bool, Option<[Key; 2]>)) {
    let colors = canvas.palette;
    canvas.rect(HINT_BAR.x, HINT_BAR.y, HINT_BAR.w, HINT_BAR.h, colors.bar);
    let mut room = TOP.0 - MARGIN;
    if tabs {
        let label = canvas.label(Label::HintTabs);
        room -= hint_w(&TABS, label, false);
        hint(canvas, room, (&TABS, label, false));
        room -= GROUP_GAP;
    }
    let mut x = MARGIN;
    let base = middle_baseline(Text::Caption, HINT_BAR.y, HINT_BAR.h);
    for h in hints {
        let w = hint_w(&h.keys, &h.label, h.is_chord);
        if x + w > room {
            note_dropped(Text::Caption.face(), x, base, &h.label);
            break;
        }
        hint(canvas, x, (&h.keys, &h.label, h.is_chord));
        x += w + GROUP_GAP;
    }
    let Some(keys) = shot else { return };
    let label = canvas.label(Label::HintScreenshot);
    let w = hint_w(&keys, label, true);
    // Screenshot keys give way to what A and B do.
    if room - w >= x {
        hint(canvas, room - w, (&keys, label, true));
    } else {
        note_dropped(Text::Caption.face(), room - w, base, label);
    }
}
