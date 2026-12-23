//! The values each setting's list offers.

pub(super) const PORTS: [&str; 7] = ["80", "3000", "5000", "8000", "8080", "8081", "8888"];
pub(super) const SHOTS: [&str; 2] = ["Both screens in one file", "Top and bottom separate files"];
pub(super) const SHOT_KEYS: [&str; 2] = ["X + Y", "ZL + ZR"];
pub(super) const QR_LIVES: [&str; 6] = ["1 minute", "2 minutes", "3 minutes", "5 minutes", "10 minutes", "15 minutes"];
pub(super) const SCREENS_OFF_AFTER: [&str; 4] = ["Never", "1 minute", "5 minutes", "15 minutes"];
pub(super) const TOUCH_DELAYS: [&str; 12] =
    ["Off", "0.1 s", "0.15 s", "0.2 s", "0.3 s", "0.4 s", "0.5 s", "0.6 s", "0.7 s", "0.8 s", "0.9 s", "1.0 s"];
pub(super) const TOUCH_DELAYS_COMMA: [&str; 12] =
    ["Off", "0,1 s", "0,15 s", "0,2 s", "0,3 s", "0,4 s", "0,5 s", "0,6 s", "0,7 s", "0,8 s", "0,9 s", "1,0 s"];
pub(super) const LEVELS: [&str; 3] = ["Key", "Normal", "Verbose"];
pub(super) const EDITOR_KEY_VALUES: [&str; 2] = ["Standard", "Vim"];
pub(super) const UNDO_SIZES: [&str; 7] = ["Off", "64 MB", "128 MB", "256 MB", "512 MB", "1 GB", "2 GB"];
/// The browser's scheme first, then the theme table's columns.
pub(super) const WEB_THEMES: [&str; 8] =
    ["Follow browser", "Dark", "Light", "Gruvbox", "Catppuccin", "Winamp", "Contrast", "Balatro"];
/// A folder picked in the chooser.
pub(super) const CHOSEN: &str = "/DCIM/shots";
/// A path too long for the row and the card.
pub(super) const LONG_PATH: &str = "/3ds/kgb/screenshots/Trips and Weekends/Coast Weekend 2026/Harbor Lights Festival";
pub(super) const DATES: [&str; 6] =
    ["MM/DD/YYYY", "MMM DD, YYYY", "DD/MM/YYYY", "DD MMM YYYY", "DD.MM.YYYY", "YYYY-MM-DD"];

/// Every row as the app lists them, headings included.
pub const ROWS: [(&str, &str); 42] = [
    ("Display", ""),
    ("Theme", "Dark"),
    ("Web theme", "Follow browser"),
    ("Language", "English"),
    ("Tab animation", "On"),
    ("CPU and RAM in status row", "Off"),
    ("Access", ""),
    ("PIN", "On"),
    ("QR code access", "3 min"),
    ("Sign out all browsers", "3"),
    ("App password", "On"),
    ("New app password", ""),
    ("Server", ""),
    ("Auto-start server", "On"),
    ("Require server restart", ""),
    ("Web page", "On"),
    ("Port", "80"),
    ("Bonjour", "On"),
    ("NAND access", "Off"),
    ("Console", ""),
    ("Lid closed", "Keep serving"),
    ("Screens off after", "5 min"),
    ("Debounce delay", "0.15 s"),
    ("LED when work ends", "Off"),
    ("Editor keys", "Standard"),
    ("Date format", "DD MMM YYYY"),
    ("Time format", "HH:MM"),
    ("Number format", "By language"),
    ("System", ""),
    ("Undo space", "128 MB"),
    ("Home log level", "Normal"),
    ("System log level", "Normal"),
    ("Screenshot options", ""),
    ("Screenshot keys", "X + Y"),
    ("Screenshots", "In one file"),
    ("Screenshots folder", "/3ds/kgb/screenshots"),
    ("Music", ""),
    ("Music folder", "/music"),
    ("Closed-lid keys", "On"),
    ("Debug", ""),
    ("Debug options", "Off"),
    ("New NAND PIN", ""),
];
