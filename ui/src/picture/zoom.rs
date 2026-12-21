//! Zoom steps, and a window that pans over a picture.

use super::Picture;
use crate::canvas::pack;
use crate::model::Seen;

/// How large a picture shows; all but Fit scale pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Zoom {
    /// As large as the room allows, shrunk if need be.
    #[default]
    Fit,
    Real,
    Double,
    Quadruple,
}

impl Zoom {
    const STEPS: [Zoom; 4] = [Zoom::Fit, Zoom::Real, Zoom::Double, Zoom::Quadruple];

    /// The size in percent; none for Fit.
    pub fn percent(self) -> Option<u32> {
        match self {
            Zoom::Fit => None,
            Zoom::Real => Some(100),
            Zoom::Double => Some(200),
            Zoom::Quadruple => Some(400),
        }
    }

    /// The power of two a pixel's size is multiplied by.
    fn shift(self) -> u32 {
        match self {
            Zoom::Fit | Zoom::Real => 0,
            Zoom::Double => 1,
            Zoom::Quadruple => 2,
        }
    }
}

/// The window's top left on the zoomed picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pan {
    pub x: i32,
    pub y: i32,
}

/// A zoom step and the window's place on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub zoom: Zoom,
    pub pan: Pan,
}

/// One axis: the picture's side, the window's room, the pan.
#[derive(Clone, Copy)]
struct Axis {
    source: usize,
    room: usize,
    pan: i32,
}

impl Axis {
    /// The side of the picture at `zoom`.
    fn side(self, zoom: Zoom) -> usize {
        self.source << zoom.shift()
    }

    /// The farthest pan at `zoom`; none where the side fits.
    fn most(self, zoom: Zoom) -> i32 {
        self.side(zoom).saturating_sub(self.room) as i32
    }

    /// The pan moved by `by`, held inside the picture.
    fn moved(self, zoom: Zoom, by: i32) -> i32 {
        self.pan.saturating_add(by).clamp(0, self.most(zoom))
    }

    /// The window's first pixel; a margin centres a small side.
    fn start(self, zoom: Zoom) -> i64 {
        match self.side(zoom).checked_sub(self.room) {
            Some(_) => i64::from(self.moved(zoom, 0)),
            None => -(((self.room - self.side(zoom)) / 2) as i64),
        }
    }

    /// The picture's pixel in the window's middle at `zoom`.
    fn looked_at(self, zoom: Zoom) -> i64 {
        (self.start(zoom) + (self.room / 2) as i64) >> zoom.shift()
    }

    /// The pan at `zoom` that centres the picture's pixel `at`.
    fn centred_on(self, at: i64, zoom: Zoom) -> i32 {
        ((at << zoom.shift()) - (self.room / 2) as i64).clamp(0, i64::from(self.most(zoom))) as i32
    }
}

impl Picture {
    /// The picture's axes against a window room.
    fn axes(&self, room: (usize, usize), pan: Pan) -> [Axis; 2] {
        [Axis { source: self.width, room: room.0, pan: pan.x }, Axis { source: self.height, room: room.1, pan: pan.y }]
    }

    /// Whether `zoom` shows more than Fit does.
    fn is_step(&self, zoom: Zoom, fit: (usize, usize)) -> bool {
        let [across, down] = self.axes(fit, Pan::default());
        zoom == Zoom::Fit || zoom.shift() > 0 || across.side(zoom) > fit.0 || down.side(zoom) > fit.1
    }

    /// The step after `zoom`; `fit` is the room Fit uses.
    pub fn next_zoom(&self, zoom: Zoom, fit: (usize, usize)) -> Zoom {
        let steps: Vec<Zoom> = Zoom::STEPS.into_iter().filter(|step| self.is_step(*step, fit)).collect();
        let at = steps.iter().position(|step| *step == zoom).map_or(0, |at| (at + 1) % steps.len());
        steps[at]
    }

    /// `view` moved by `by`, held inside the picture.
    pub fn panned(&self, view: View, by: Pan, room: (usize, usize)) -> View {
        let [across, down] = self.axes(room, view.pan);
        View { pan: Pan { x: across.moved(view.zoom, by.x), y: down.moved(view.zoom, by.y) }, ..view }
    }

    /// The view at `zoom` keeping `from`'s centre.
    pub fn zoomed_to(&self, from: View, zoom: Zoom, room: (usize, usize)) -> View {
        let at = |axis: Axis| match from.zoom {
            Zoom::Fit => (axis.source / 2) as i64,
            _ => axis.looked_at(from.zoom),
        };
        let [across, down] = self.axes(room, from.pan);
        View { zoom, pan: Pan { x: across.centred_on(at(across), zoom), y: down.centred_on(at(down), zoom) } }
    }

    /// The picture's own pixels the window shows; Fit shows all.
    pub fn seen(&self, view: View, room: (usize, usize)) -> Seen {
        let [across, down] = self.axes(room, view.pan);
        let shift = view.zoom.shift();
        let edges = |axis: Axis| {
            let first = axis.start(view.zoom).max(0);
            let last = (axis.start(view.zoom) + axis.room as i64).min(axis.side(view.zoom) as i64);
            ((first >> shift) as usize, ((last + (1 << shift) - 1) >> shift) as usize)
        };
        if view.zoom == Zoom::Fit {
            return Seen { left: 0, top: 0, right: self.width, bottom: self.height };
        }
        let ((left, right), (top, bottom)) = (edges(across), edges(down));
        Seen { left, top, right, bottom }
    }

    /// The window's pixels, a smaller picture centred on `background`.
    pub fn window(&self, view: View, room: (usize, usize), background: u32) -> Vec<u16> {
        let [across, down] = self.axes(room, view.pan);
        let (left, top) = (across.start(view.zoom), down.start(view.zoom));
        let shift = view.zoom.shift();
        let mut area = vec![pack(background); room.0 * room.1];
        // The window's columns the picture covers.
        let covered = (-left).max(0) as usize..(across.side(view.zoom) as i64 - left).clamp(0, room.0 as i64) as usize;
        let rows = (-top).max(0) as usize..(down.side(view.zoom) as i64 - top).clamp(0, room.1 as i64) as usize;
        for (y, line) in area.chunks_exact_mut(room.0).enumerate().filter(|(y, _)| rows.contains(y)) {
            let source = self.row(((top + y as i64) >> shift) as usize);
            let across = &mut line[covered.clone()];
            if shift == 0 {
                across.copy_from_slice(&source[(left + covered.start as i64) as usize..][..covered.len()]);
            } else {
                let from = left + covered.start as i64;
                across
                    .iter_mut()
                    .enumerate()
                    .for_each(|(i, slot)| *slot = source[((from + i as i64) >> shift) as usize]);
            }
        }
        area
    }
}

#[cfg(test)]
mod tests;
