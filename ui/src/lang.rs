//! The languages and labels, which live in the `lang` crate.

use crate::font::{self, Face};

pub use ::lang::{FaceName, KeyboardId, Label, Language, Locale, Marks, NumberFormat, app, capitalized};

/// The face of a label's role; only `ui` knows faces.
pub trait LabelFace {
    fn face(self) -> &'static Face;
}

impl LabelFace for Label {
    fn face(self) -> &'static Face {
        face(self.face_name())
    }
}

/// The face a table's face name stands for.
pub fn face(name: FaceName) -> &'static Face {
    match name {
        FaceName::Small => font::SMALL,
        FaceName::Label => font::LABEL,
        FaceName::Body => font::BODY,
        FaceName::Bold => font::BOLD,
        FaceName::Title => font::TITLE,
        FaceName::Big => font::BIG,
        FaceName::Fine => font::FINE,
        FaceName::Tiny => font::TINY,
    }
}
