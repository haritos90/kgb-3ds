//! Zoom and pan over the picture held.

use std::sync::Arc;

use ui::model::Zooming;
use ui::palette::MATTE;
use ui::picture::{Pan, Picture, View, Zoom};
use ui::screens::{PICTURE_WINDOW, TOP};

#[cfg(test)]
use super::super::looks::Shot;
use super::super::looks::Shown;
use crate::nav::Keys;

/// The room a fitted picture takes: the top screen.
const FIT_ROOM: (usize, usize) = (TOP.0 as usize, TOP.1 as usize);
/// Pixels the window moves for one pad step.
const PAN_STEP: i32 = 32;

/// The view of a held picture, and its window.
#[derive(Default)]
pub struct Zoomed {
    view: View,
    /// The window's pixels; none while the picture is fitted.
    window: Option<Arc<[u16]>>,
}

impl Shown {
    pub fn is_zoomed(&self) -> bool {
        self.zoomed.view.zoom != Zoom::Fit
    }

    /// What the top screen draws: window, else fitted rows.
    pub fn on_top(&self) -> Arc<[u16]> {
        self.zoomed.window.clone().unwrap_or_else(|| self.rows.clone())
    }

    /// The zoom and the part seen; none without the picture.
    pub fn zooming(&self) -> Option<Zooming> {
        let picture = self.picture.as_ref()?;
        let view = self.zoomed.view;
        let seen = picture.seen(view, PICTURE_WINDOW);
        Some(Zooming { percent: view.zoom.percent(), width: picture.width, height: picture.height, seen })
    }

    /// Moves to the view `change` makes of this one.
    fn view_with(&mut self, change: impl FnOnce(&Picture, View) -> View) {
        let Some(picture) = &self.picture else { return };
        let from = self.zoomed.view;
        let view = change(picture, from);
        if view != from {
            let window = (view.zoom != Zoom::Fit).then(|| Arc::from(picture.window(view, PICTURE_WINDOW, MATTE)));
            self.zoomed = Zoomed { view, window };
        }
    }

    /// The next zoom step, from Fit round to Fit.
    pub fn zoom_step(&mut self) {
        self.view_with(|picture, view| {
            let next = picture.next_zoom(view.zoom, FIT_ROOM);
            picture.zoomed_to(view, next, PICTURE_WINDOW)
        });
    }

    /// The window moved by the pad's steps and a drag.
    pub fn pan(&mut self, keys: &Keys) {
        let (x, y) = keys.pan.unwrap_or_default();
        let by = Pan { x: keys.side * PAN_STEP + x, y: keys.up_down * PAN_STEP + y };
        self.view_with(|picture, view| picture.panned(view, by, PICTURE_WINDOW));
    }

    /// Lets the picture and window go; fitted rows stay.
    pub fn release(&mut self) {
        self.picture = None;
        self.zoomed = Zoomed::default();
    }

    /// Bytes held: picture, fitted rows, window, a split's other screen.
    #[cfg(test)]
    pub fn held_bytes(&self) -> usize {
        let other = match &self.shot {
            Some(Shot::Split(rows)) => size_of_val(&**rows),
            _ => 0,
        };
        let window = self.zoomed.window.as_deref().map_or(0, size_of_val);
        self.picture.as_ref().map_or(0, Picture::held_bytes) + size_of_val(&*self.rows) + window + other
    }
}

#[cfg(test)]
mod tests;
