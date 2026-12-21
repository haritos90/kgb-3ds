//! The keys `title_card.tsv` uses; the build reads them too.

/// In `CardType`'s order.
pub const TYPE_KEYS: [&str; 6] = ["game", "homebrew", "system", "ds", "gba", "older"];

/// In `Attribute`'s order.
pub const ATTRIBUTE_KEYS: [&str; 16] = [
    "type",
    "form",
    "via",
    "runs",
    "base",
    "update",
    "dlc",
    "publisher",
    "code",
    "version",
    "latest",
    "play_time",
    "screen_time",
    "launches",
    "last",
    "encryption",
];

/// Rows of the card's table.
pub const TABLE_ROWS: i32 = 5;
