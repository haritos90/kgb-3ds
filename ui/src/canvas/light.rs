//! What a key held alone lights while it is down.

use std::mem;

use super::{Bounds, Canvas};
use crate::model::{Held, Key};

/// Nothing lies inside; a probe paints nothing.
const NOWHERE: Bounds = Bounds { left: 0, top: 0, right: 0, bottom: 0 };

/// The key held, and how its controls are drawn.
#[derive(Default)]
pub(super) struct Light {
    /// Whatever this acts through lights.
    held: Option<Held>,
    /// Under a sheet or a prompt, nothing lights.
    is_covered: bool,
    /// Text and marks on a lit face take this ink.
    pub ink: Option<u32>,
    /// On a selection, plain inks take the selection's own.
    is_selected: bool,
    /// While probing: the keys looked for, where they lie.
    probe: Option<Probe>,
}

struct Probe {
    held: [Option<Held>; 2],
    found: Vec<Bounds>,
}

impl Light {
    pub(super) fn is_probing(&self) -> bool {
        self.probe.is_some()
    }
}

/// Runs `draw` with host test notes set aside.
#[cfg(not(target_os = "horizon"))]
fn unnoted(draw: impl FnOnce()) {
    super::record::set_aside(draw);
}

#[cfg(target_os = "horizon")]
fn unnoted(draw: impl FnOnce()) {
    draw();
}

impl Canvas {
    /// Runs `draw` with `held` lighting what it acts through.
    pub(crate) fn holding(&mut self, held: Option<Held>, draw: impl FnOnce(&mut Canvas)) {
        let before = self.light.held;
        self.light.held = held;
        draw(self);
        self.light.held = before;
    }

    /// Runs `draw` lighting nothing while `is_covered`.
    pub(crate) fn covered(&mut self, is_covered: bool, draw: impl FnOnce(&mut Canvas)) {
        let before = self.light.is_covered;
        self.light.is_covered |= is_covered;
        draw(self);
        self.light.is_covered = before;
    }

    /// Whether a control answering `keys` in the area lights.
    pub(crate) fn lights(&mut self, keys: &[Key], x: i32, y: i32, w: i32, h: i32) -> bool {
        self.lights_by(|held| held.key().is_some_and(|key| keys.contains(&key)), x, y, w, h)
    }

    /// Whether a control in the area lights for what `answers`.
    pub(crate) fn lights_by(&mut self, answers: impl Fn(Held) -> bool, x: i32, y: i32, w: i32, h: i32) -> bool {
        if self.light.is_covered {
            return false;
        }
        let area = self.bounds.meet(x, y, w, h);
        if let Some(probe) = &mut self.light.probe
            && probe.held.iter().flatten().any(|held| answers(*held))
            && area.right > area.left
            && area.bottom > area.top
        {
            probe.found.push(area);
        }
        self.light.held.is_some_and(answers)
    }

    /// Runs `draw` with its text and marks in `ink`.
    pub(crate) fn inked(&mut self, ink: u32, draw: impl FnOnce(&mut Canvas)) {
        let before = self.light.ink.replace(ink);
        draw(self);
        self.light.ink = before;
    }

    /// Whether drawing now lies on a lit face.
    pub(crate) fn is_lit(&self) -> bool {
        self.light.ink.is_some()
    }

    /// Runs `draw` for a face with inks of its own.
    pub(crate) fn own_inks(&mut self, draw: impl FnOnce(&mut Canvas)) {
        let before = (self.light.ink.take(), mem::take(&mut self.light.is_selected));
        draw(self);
        (self.light.ink, self.light.is_selected) = before;
    }

    /// Runs `draw` as a shadow: own inks, noted nowhere.
    pub(crate) fn shadow(&mut self, draw: impl FnOnce(&mut Canvas)) {
        unnoted(|| self.own_inks(draw));
    }

    /// Runs `draw` on a selection, its plain inks swapped.
    pub(crate) fn selected(&mut self, draw: impl FnOnce(&mut Canvas)) {
        let before = mem::replace(&mut self.light.is_selected, true);
        draw(self);
        self.light.is_selected = before;
    }

    /// The ink text and marks drawn in `ink` take.
    pub(super) fn ink_for(&self, ink: u32) -> u32 {
        match self.light.ink {
            Some(lit) => lit,
            None if self.light.is_selected => self.palette.on_selection(ink),
            None => ink,
        }
    }

    /// Draws again, with `draw`, where what `held` lights lies.
    pub(crate) fn relight(&mut self, held: [Option<Held>; 2], draw: impl Fn(&mut Canvas)) {
        self.light.probe = Some(Probe { held, found: Vec::new() });
        unnoted(|| draw(self));
        let found = self.light.probe.take().map_or_default(|probe| probe.found);
        for area in found {
            self.clipped(area.left, area.top, area.right - area.left, area.bottom - area.top, &draw);
        }
    }

    /// Where pixels may land: nowhere while probing.
    pub(super) fn painted(&self) -> Bounds {
        if self.light.is_probing() { NOWHERE } else { self.bounds }
    }
}
