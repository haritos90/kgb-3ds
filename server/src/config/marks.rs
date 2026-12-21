//! Former decimal and thousands marks, carried to a number format.

use lang::{Language, Marks, NumberFormat};

use super::Settings;
use super::field::Listed;

/// A former mark; `language` is skipped, keeping the language's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    None,
    Space,
    Point,
    Comma,
    Apostrophe,
}

impl Mark {
    fn text(self) -> &'static str {
        match self {
            Mark::None => "",
            Mark::Space => "\u{a0}",
            Mark::Point => ".",
            Mark::Comma => ",",
            Mark::Apostrophe => "\u{2019}",
        }
    }

    /// Whether the former decimal setting offered it.
    pub fn is_decimal(self) -> bool {
        matches!(self, Mark::Point | Mark::Comma)
    }
}

impl Listed for Mark {
    const VALUES: &'static [Mark] = &[Mark::None, Mark::Space, Mark::Point, Mark::Comma, Mark::Apostrophe];

    fn name(self) -> &'static str {
        match self {
            Mark::None => "none",
            Mark::Space => "space",
            Mark::Point => "point",
            Mark::Comma => "comma",
            Mark::Apostrophe => "apostrophe",
        }
    }
}

/// A former decimal mark, grouped as the language groups.
pub(super) fn carry_decimal(settings: &mut Settings, decimal: Mark) {
    settings.number_format = nearest(decimal.text(), settings.language.marks().group());
}

/// A former grouping, beside the decimal mark read before it.
pub(super) fn carry_thousands(settings: &mut Settings, thousands: Mark) {
    settings.number_format = nearest(settings.locale().marks.decimal(), thousands.text());
}

/// The listed format writing numbers as the former marks did.
fn nearest(decimal: &str, group: &str) -> NumberFormat {
    // One mark twice was written without grouping.
    let group = if group == decimal { "" } else { group };
    // No format groups a decimal comma with apostrophes.
    let group = if (decimal, group) == (",", "\u{2019}") { "\u{a0}" } else { group };
    let writes = |format: &NumberFormat| {
        let marks = Marks::new(Language::DEFAULT, *format);
        *format != NumberFormat::ByLanguage && (marks.decimal(), marks.group()) == (decimal, group)
    };
    NumberFormat::ALL.into_iter().find(writes).unwrap_or_default()
}
