//! A picture on the screens, and its neighbours.

use std::sync::Arc;

use server::platform::Entry;
use server::screenshot;
use ui::Label;
use ui::model::controls;
use ui::model::{Bottom, FileKind, Key, PictureControls, PictureSwitch, ShotScreen};
use ui::picture;
use ui::screens::FILE_LIST_ROWS;
use ui::screens::TOP;

use super::looks::{Found, Item, Partner, Shot, Shown};
use super::panel::pixels;
use super::{Keys, Origin, Page, State, kinds};

use crate::language;
use crate::nav::control::Control;

pub use self::zoom::Zoomed;

mod zoom;

/// The keys that pan a zoomed picture.
const PAD: [Key; 4] = [Key::Up, Key::Down, Key::Left, Key::Right];

/// A picture's size in pixels.
#[derive(Clone, Copy)]
struct Size {
    width: usize,
    height: usize,
}

impl Size {
    /// Whether Fill makes it larger on the top screen.
    fn can_fill(self) -> bool {
        picture::can_fill(self.width, self.height, TOP.0 as usize, TOP.1 as usize)
    }
}

impl State {
    /// Notes where pictures sit, once the entries change.
    pub(super) fn find_pictures(&mut self) {
        let is_picture = |(_, entry): &(usize, &Entry)| kinds::of(entry) == FileKind::Picture;
        self.pictures = self.entries.iter().enumerate().filter(is_picture).map(|(at, _)| at).collect();
    }

    /// How many pictures sit at or before the cursor.
    fn pictures_to_cursor(&self) -> usize {
        self.pictures.partition_point(|at| *at <= self.file.cursor())
    }

    /// The nearest picture before or after `at`.
    fn picture_beside(&self, at: usize, by: i32) -> Option<usize> {
        let before = self.pictures.partition_point(|picture| *picture < at);
        match by.signum() {
            -1 => before.checked_sub(1).map(|i| self.pictures[i]),
            1 => self.pictures.get(self.pictures.partition_point(|picture| *picture <= at)).copied(),
            _ => None,
        }
    }

    /// The picture beside the cursor; a split pair counts once.
    fn neighbour(&self, by: i32) -> Option<usize> {
        let next = self.picture_beside(self.file.cursor(), by)?;
        let is_partner = |partner: String| self.entries.get(next).is_some_and(|entry| entry.name == partner);
        if self.split_partner().is_some_and(is_partner) { self.picture_beside(next, by) } else { Some(next) }
    }

    /// The other picture of `item`'s pair saved apart, when listed.
    pub(super) fn partner_of(&self, item: &Item) -> Option<Partner> {
        let paired = screenshot::paired(item.name())?;
        let entry = self.entries.iter().find(|entry| entry.name == paired.partner)?;
        Some(Partner { item: Item::new(&self.dir, entry), part: paired.part })
    }

    /// The other picture's name while the cursor's pair shows split.
    fn split_partner(&self) -> Option<String> {
        let is_split = matches!(self.cursor_shown()?.shot, Some(Shot::Split(_))) && self.shown_as.splits_shots;
        let entry = self.entries.get(self.file.cursor()).filter(|_| is_split)?;
        screenshot::paired(&entry.name).map(|paired| paired.partner)
    }

    /// The picture at the cursor as shown, once decoded.
    fn cursor_shown(&self) -> Option<&Shown> {
        let item = self.cursor_item()?;
        self.viewed.as_ref().filter(|viewed| viewed.item == item).map(|viewed| &viewed.shown)
    }

    fn cursor_shown_mut(&mut self) -> Option<&mut Shown> {
        let item = self.cursor_item()?;
        self.viewed.as_mut().filter(|viewed| viewed.item == item).map(|viewed| &mut viewed.shown)
    }

    /// Whether the picture at the cursor is zoomed in.
    fn is_zoomed(&self) -> bool {
        self.cursor_shown().is_some_and(Shown::is_zoomed)
    }

    /// The size of the picture at the cursor, once read.
    fn cursor_size(&self) -> Option<Size> {
        let shown = self.cursor_shown().map(|shown| Size { width: shown.width, height: shown.height });
        shown.or_else(|| match self.looks.get(&self.cursor_item()?).map(|look| &look.found) {
            Some(Found::Picture(Ok(thumb))) => Some(Size { width: thumb.width, height: thumb.height }),
            _ => None,
        })
    }

    /// What Y switches on the picture at the cursor.
    fn cursor_switch(&self) -> Option<PictureSwitch> {
        if self.is_zoomed() {
            return None;
        }
        if self.cursor_shown().is_some_and(|shown| shown.shot.is_some()) {
            return Some(PictureSwitch::Screens);
        }
        self.cursor_size().filter(|size| size.can_fill()).map(|_| PictureSwitch::Scale(self.shown_as.scale))
    }

    /// Whether the picture shown is made as Y last chose.
    pub(super) fn is_shown_as_wanted(&self) -> bool {
        self.viewed.as_ref().is_none_or(|viewed| viewed.shown.made_as == self.shown_as)
    }

    /// A zooms; the pad pans or steps.
    pub(super) fn picture_input(&mut self, keys: &Keys) {
        if keys.is_pressed(controls::picture::BACK.key) {
            self.page = Page::List;
        } else if keys.is_pressed(controls::picture::OPTIONS.key) {
            self.page = Page::Actions { cursor: 0, from: Origin::Picture };
        } else if keys.is_pressed(controls::picture::ZOOM.key) {
            self.cursor_shown_mut().iter_mut().for_each(|shown| shown.zoom_step());
        } else if self.is_zoomed() {
            self.cursor_shown_mut().iter_mut().for_each(|shown| shown.pan(keys));
        } else if keys.is_pressed(controls::picture::FILL.key)
            && let Some(switch) = self.cursor_switch()
        {
            let wanted = &mut self.shown_as;
            match switch {
                PictureSwitch::Screens => wanted.splits_shots = !wanted.splits_shots,
                PictureSwitch::Scale(scale) => wanted.scale = scale.toggled(),
            }
        } else if let Some(at) = self.neighbour(keys.side) {
            self.file.jump(at, self.entries.len(), FILE_LIST_ROWS);
        }
    }

    /// The bottom screen of a picture of both, while split.
    fn split_bottom(&self) -> Option<Arc<[u16]>> {
        match &self.viewed.as_ref()?.shown.shot {
            Some(Shot::Split(rows)) if self.shown_as.splits_shots => Some(rows.clone()),
            _ => None,
        }
    }

    pub(super) fn picture_bottom(&self) -> Bottom {
        if let Some(rows) = self.split_bottom() {
            return Bottom::Shot(ShotScreen { rows });
        }
        let entry = self.entries.get(self.file.cursor());
        let size = self.cursor_size();
        let about = entry.map(|entry| [kinds::format(&entry.name).to_string(), language::size(entry.size)]);
        let (before, total) = (self.pictures_to_cursor(), self.pictures.len());
        Bottom::Picture(PictureControls {
            name: entry.map_or_default(|entry| entry.name.clone()),
            position: language::fill(
                Label::PositionOf,
                &[&language::count(before as u64), &language::count(total as u64)],
            ),
            facts: size
                .map(|size| pixels(size.width, size.height))
                .into_iter()
                .chain(about.into_iter().flatten())
                .collect(),
            folder: self.dir.clone(),
            has_previous: !self.is_zoomed() && self.neighbour(-1).is_some(),
            has_next: !self.is_zoomed() && self.neighbour(1).is_some(),
            has_options: true,
            switch: self.cursor_switch(),
            zoom: self.cursor_shown().and_then(Shown::zooming),
        })
    }

    /// Zoom, Pan while zoomed, and Back.
    pub(super) fn picture_controls(&self, back: Control) -> Vec<Control> {
        let can_zoom = self.cursor_shown().and_then(Shown::zooming).is_some();
        let zoom = can_zoom.then(|| Control::bound(&controls::picture::ZOOM));
        let pan = self.is_zoomed().then(|| Control::listed(&PAD, Label::ControlPan));
        zoom.into_iter().chain(pan).chain([back]).collect()
    }
}

#[cfg(test)]
mod tests;
