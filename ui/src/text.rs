//! What a text is: its face and its colour role.

use crate::font::{self, Face};
use crate::palette::Palette;

/// Every kind of text the screens draw.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Text {
    /// Large readouts: an address, a notice, a setting's value.
    Display,
    /// Screen, sheet and prompt titles.
    Title,
    /// Values, names and buttons that stand out.
    Value,
    /// Running text: row names, lines, messages.
    Body,
    /// Reader text at 10, 12, 15, 18 and 21 pixels.
    Read10,
    Read12,
    Read15,
    Read18,
    Read21,
    /// The line an empty list shows.
    Empty,
    /// Keys, letters, tags and compact values.
    Compact,
    /// The labels of values, notes, hints.
    Caption,
    /// Small values: the clock, sizes, log lines.
    Detail,
    /// A section's name over its rows.
    Heading,
    /// Control labels, versions and filter pills.
    Fine,
    /// Key caps on controls, legends and forms.
    Tiny,
}

/// A face and the colour it is drawn in.
#[derive(Clone, Copy)]
pub struct Pen {
    face: &'static Face,
    ink: u32,
}

/// A text drawn by its role, or in another colour.
pub trait Style: Copy {
    fn face(self) -> &'static Face;

    /// Its face and colour in `colors`.
    fn pen(self, colors: &Palette) -> Pen;
}

impl Text {
    pub const ALL: [Text; 16] = [
        Text::Display,
        Text::Title,
        Text::Value,
        Text::Body,
        Text::Read10,
        Text::Read12,
        Text::Read15,
        Text::Read18,
        Text::Read21,
        Text::Empty,
        Text::Compact,
        Text::Caption,
        Text::Detail,
        Text::Heading,
        Text::Fine,
        Text::Tiny,
    ];

    pub fn face(self) -> &'static Face {
        match self {
            Text::Display => font::BIG,
            Text::Title => font::TITLE,
            Text::Value => font::BOLD,
            Text::Body | Text::Empty => font::BODY,
            Text::Read10 => font::READ_10,
            Text::Read12 => font::READ_12,
            Text::Read15 => font::READ_15,
            Text::Read18 => font::READ_18,
            Text::Read21 => font::READ_21,
            Text::Compact => font::LABEL,
            Text::Caption | Text::Detail => font::SMALL,
            Text::Heading | Text::Fine => font::FINE,
            Text::Tiny => font::TINY,
        }
    }

    /// Its colour role's colour in `colors`.
    pub fn ink(self, colors: &Palette) -> u32 {
        match self {
            Text::Display
            | Text::Title
            | Text::Value
            | Text::Body
            | Text::Compact
            | Text::Detail
            | Text::Read10
            | Text::Read12
            | Text::Read15
            | Text::Read18
            | Text::Read21 => colors.text,
            Text::Empty | Text::Caption | Text::Heading | Text::Fine | Text::Tiny => colors.muted_text,
        }
    }

    /// This text in `ink` instead of its role's colour.
    pub fn inked(self, ink: u32) -> Pen {
        Pen { face: self.face(), ink }
    }

    pub fn width(self, text: &str) -> i32 {
        self.face().width(text)
    }
}

impl Style for Text {
    fn face(self) -> &'static Face {
        Text::face(self)
    }

    fn pen(self, colors: &Palette) -> Pen {
        Pen { face: self.face(), ink: self.ink(colors) }
    }
}

impl Pen {
    /// `face` in `ink`, for faces no kind of text names.
    pub fn new(face: &'static Face, ink: u32) -> Pen {
        Pen { face, ink }
    }

    pub fn ink(self) -> u32 {
        self.ink
    }
}

impl Style for Pen {
    fn face(self) -> &'static Face {
        self.face
    }

    fn pen(self, _: &Palette) -> Pen {
        self
    }
}
