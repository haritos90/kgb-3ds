//! An open list of values: move, scroll, pick or close.

use server::config::Offer;
use ui::Label;
use ui::model::{Key, Picker, Place};
use ui::screens::PICKER_WINDOW;

use crate::nav::{Control, Keys};

/// A and B while a list is open.
pub const CONTROLS: [Control; 2] =
    [Control::named(&[Key::A], Label::ControlSelect), Control::named(&[Key::B], Label::ControlBack)];

/// What a frame's input does to an open list.
pub enum Picked {
    Stay,
    Close,
    Chosen(usize),
}

/// A list of `count` values, on value `at`.
pub fn open(at: usize, count: usize) -> Place {
    Place::at(at, count, PICKER_WINDOW)
}

/// `offer` as a list over the page, spelled by `text`.
pub fn picker<T>(title: String, offer: &Offer<T>, place: Place, text: impl FnMut(&T) -> String) -> Picker {
    Picker {
        title,
        options: offer.values.iter().map(text).collect(),
        selected: offer.selected,
        default: offer.default,
        cursor: place.cursor(),
        offset: place.offset(),
        samples: Vec::new(),
    }
}

/// Moves, scrolls, closes or picks.
pub fn input(place: &mut Place, keys: &Keys, count: usize) -> Picked {
    if keys.is_pressed(Key::B) {
        return Picked::Close;
    }
    if let Some(i) = keys.row.filter(|i| *i < count) {
        return Picked::Chosen(i);
    }
    if keys.is_pressed(Key::A) && count > 0 {
        return Picked::Chosen(place.cursor().min(count - 1));
    }
    place.scroll(keys.scroll, count, PICKER_WINDOW);
    place.nudge(keys.up_down, count, PICKER_WINDOW);
    Picked::Stay
}
