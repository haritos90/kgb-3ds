//! One shape for every touch-screen page: header, body, controls, tabs.

use std::slice;

use super::button::{self, Button};
use super::header::{self, BACK_TOUCH, Header};
use super::measure::COLUMN_GAP;
use super::parts::Rect;
use super::rows::Scroller;
use crate::canvas::Canvas;
use crate::lang::{Language, Locale};
use crate::model::{Flowing, Key, Picker, Sheet, Touch};

/// What runs along a page's bottom edge.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Frame {
    Tabs,
    /// The page takes the whole screen.
    Whole,
}

/// The header, and any button of the page's at right.
pub(super) struct Head<'a> {
    header: Header<'a>,
    button: Option<Button<'a>>,
}

impl<'a> From<Header<'a>> for Head<'a> {
    fn from(header: Header<'a>) -> Head<'a> {
        Head { header, button: None }
    }
}

impl<'a> Head<'a> {
    /// The title ends before the page's own `button`.
    pub(super) fn with(header: Header<'a>, button: Button<'a>) -> Head<'a> {
        Head { header: header.until(button.area.x - COLUMN_GAP), button: Some(button) }
    }
}

/// What lies over a page.
#[derive(Clone, Copy)]
pub(super) enum Layer<'a> {
    /// A row's values; the tabs are drawn over its dimming.
    Values {
        picker: &'a Picker,
        /// Takes every tap and drag; else the tabs answer first.
        is_modal: bool,
    },
    /// The clock editor, over the tabs too.
    Clock(&'a Sheet),
}

/// A page as data: drawing and taps read these parts.
pub(super) struct Shape<'a> {
    pub head: Option<Head<'a>>,
    /// The page's buttons, each answering with its key.
    pub controls: Vec<Button<'a>>,
    /// False while a pressed control works: none answers.
    pub is_live: bool,
}

impl<'a> Shape<'a> {
    pub(super) fn new(head: impl Into<Option<Head<'a>>>, controls: Vec<Button<'a>>) -> Shape<'a> {
        Shape { head: head.into(), controls, is_live: true }
    }

    /// A body alone: no header, no controls.
    pub(super) fn bare() -> Shape<'a> {
        Shape::new(None, Vec::new())
    }
}

impl<'a> From<Header<'a>> for Option<Head<'a>> {
    fn from(header: Header<'a>) -> Option<Head<'a>> {
        Some(header.into())
    }
}

/// A touch-screen page in the one shape.
pub(super) trait Page {
    fn shape(&self, locale: Locale) -> Shape<'_>;

    /// What lies between the header and the controls.
    fn body(&self, canvas: &mut Canvas, shape: &Shape);

    /// Parts of the body that animate with `flow`.
    fn flow(&self, _canvas: &mut Canvas, _flow: Option<Flowing>) {}

    fn frame(&self) -> Frame {
        Frame::Tabs
    }

    /// A switch under a tap, before the bar's reach.
    fn switch(&self, _x: i32, _y: i32) -> Option<Touch> {
        None
    }

    /// The body's own parts under a tap: rows, chips, cells.
    fn touch(&self, _lang: Language, _x: i32, _y: i32) -> Option<Touch> {
        None
    }

    /// The list a finger drags.
    fn scroller(&self) -> Option<Scroller> {
        None
    }

    /// Where a drag off the controls moves a picture.
    fn pan_area(&self) -> Option<Rect> {
        None
    }

    fn layer(&self) -> Option<Layer<'_>> {
        None
    }
}

/// The header, the body, then the controls.
pub(super) fn draw(canvas: &mut Canvas, page: &dyn Page, flow: Option<Flowing>) {
    let shape = page.shape(canvas.locale());
    if let Some(head) = &shape.head {
        header::draw(canvas, &head.header);
        if let Some(own) = &head.button {
            button::draw(canvas, own);
        }
    }
    page.body(canvas, &shape);
    page.flow(canvas, flow);
    button::draw_all(canvas, &shape.controls);
}

/// Back, the header's button, a control, then the body.
pub(super) fn hit(page: &dyn Page, locale: Locale, x: i32, y: i32) -> Option<Touch> {
    let shape = page.shape(locale);
    let head = shape.head.as_ref();
    if head.is_some_and(|head| head.header.has_back()) && BACK_TOUCH.has(x, y) {
        return Some(Touch::Key(Key::B));
    }
    let own = head.and_then(|head| head.button.as_ref()).and_then(|own| button::hit(slice::from_ref(own), x, y));
    let control = || button::hit(&shape.controls, x, y).filter(|_| shape.is_live);
    own.or_else(control).or_else(|| page.touch(locale.language, x, y))
}
