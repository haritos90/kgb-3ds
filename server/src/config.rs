//! Settings, PINs and the settings file.

use std::time::Duration;
use std::{fmt, io};

use lang::{Label, Language, Locale, NumberFormat};

use crate::failure::Failure;
use crate::message::level::Level;
use crate::period::SCREENS_OFF_AFTER;
use crate::platform::{Io, MEASURED_IO};
use crate::time::{DateFormat, Formats, TimeFormat, Zone};

mod app_password;
mod field;
pub mod file;
mod folder;
mod link_life;
mod marks;
mod music;
mod names;
mod offer;
mod order;
mod pacing;
mod question;
mod reader;
mod region_first;
pub mod registry;
pub mod restart;
mod touch;
mod undo;
mod updates;
mod view;
mod web_theme;
mod zone;

pub use app_password::{APP_PASSWORD_LETTERS, AppPassword};
pub use file::{Found, Stored};
pub use folder::Folder;
pub use lang::Theme;
pub use link_life::LinkLife;
pub use music::{DEFAULT_MUSIC_VOLUME, MAX_MUSIC_VOLUME, Repeat};
pub use offer::Offer;
pub use order::{Layout, Order, SortKey, Sorted};
pub use pacing::{SOCKET_SERVICE_BYTES, is_socket_service};
pub use question::{Answer, Answered, Press, Question, Reply, Wording};
pub use reader::ReaderSize;
pub use region_first::RegionFirst;
pub use touch::TouchDelay;
pub use undo::{UNDO_SPACE_OFFERED, UndoSpace};
pub use updates::AppUpdates;
pub use view::{Columns, Filter, View};
pub use web_theme::WebTheme;
pub use zone::zone_offer;

pub const PORTS: [u16; 7] = [80, 8080, 8000, 8888, 5000, 8081, 3000];
pub const PIN_DIGITS: usize = 6;
/// How many PINs there are.
const PIN_COUNT: u32 = 10u32.pow(PIN_DIGITS as u32);
const PIN_RANDOM_BYTES: usize = 4;
/// Draws all repeating a taken PIN mean a broken source.
const PIN_DRAWS: usize = 8;

/// How a screenshot is saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screenshots {
    /// One picture, the bottom screen centred under the top.
    #[default]
    Merged,
    /// A picture for each screen.
    Apart,
}

/// The keys that, held together, save a screenshot.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScreenshotKeys {
    /// On every console.
    #[default]
    XAndY,
    /// The shoulder keys only a New 3DS has.
    ZlAndZr,
}

impl ScreenshotKeys {
    /// What the console takes: X and Y without ZL, ZR.
    pub fn on(self, is_new_3ds: bool) -> ScreenshotKeys {
        if is_new_3ds { self } else { ScreenshotKeys::XAndY }
    }
}

/// The keys the text editor takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EditorKeys {
    /// The keys on the touch screen.
    #[default]
    Standard,
    /// Vim's modes and commands.
    Vim,
}

/// How long lit screens wait for a key before dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScreensOff {
    Never,
    OneMinute,
    #[default]
    FiveMinutes,
    FifteenMinutes,
}

impl ScreensOff {
    /// In the order of the setting's options.
    pub const ALL: [ScreensOff; 4] =
        [ScreensOff::Never, ScreensOff::OneMinute, ScreensOff::FiveMinutes, ScreensOff::FifteenMinutes];

    /// The choice as its setting row words it.
    pub fn label(self) -> Label {
        match self {
            ScreensOff::Never => Label::ValueScreensNever,
            ScreensOff::OneMinute => Label::ValueOneMinute,
            ScreensOff::FiveMinutes => Label::ValueFiveMinutes,
            ScreensOff::FifteenMinutes => Label::ValueFifteenMinutes,
        }
    }

    /// The wait without a key; none keeps the screens lit.
    pub fn after(self) -> Option<Duration> {
        let [one, five, fifteen] = SCREENS_OFF_AFTER;
        match self {
            ScreensOff::Never => None,
            ScreensOff::OneMinute => Some(one),
            ScreensOff::FiveMinutes => Some(five),
            ScreensOff::FifteenMinutes => Some(fifteen),
        }
    }
}

/// A check that runs by itself, by its own setting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    /// The app's own newest version.
    App,
    /// The homebrew list.
    List,
    /// The games table.
    Games,
}

impl Check {
    pub const ALL: [Check; 3] = [Check::App, Check::List, Check::Games];
}

/// The digits browsers sign in with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pin([u8; PIN_DIGITS]);

impl Pin {
    /// The PIN `text` spells: six digits.
    pub fn parse(text: &str) -> Option<Pin> {
        let digits: [u8; PIN_DIGITS] = text.as_bytes().try_into().ok()?;
        digits.iter().all(u8::is_ascii_digit).then_some(Pin(digits))
    }

    /// A PIN made from the first bytes of `random`.
    pub fn from_random(random: &[u8]) -> Pin {
        let number = random.iter().take(PIN_RANDOM_BYTES).fold(0u32, |n, &byte| n << 8 | u32::from(byte));
        let mut rest = number % PIN_COUNT;
        let mut digits = [b'0'; PIN_DIGITS];
        for digit in digits.iter_mut().rev() {
            *digit += (rest % 10) as u8;
            rest /= 10;
        }
        Pin(digits)
    }

    /// A random PIN none of `taken`; none without random bytes.
    pub fn new_besides(taken: &[Pin], mut random: impl FnMut(&mut [u8]) -> io::Result<()>) -> io::Result<Pin> {
        for _ in 0..PIN_DRAWS {
            let mut bytes = [0u8; PIN_RANDOM_BYTES];
            random(&mut bytes)?;
            let pin = Pin::from_random(&bytes);
            if !taken.contains(&pin) {
                return Ok(pin);
            }
        }
        Err(Failure::RandomUnavailable.io(io::ErrorKind::InvalidData))
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or_default()
    }

    /// The six digits split in two for reading.
    pub fn spaced(&self) -> String {
        let (first, last) = self.as_str().split_at(PIN_DIGITS / 2);
        format!("{first} {last}")
    }

    /// Whether `text` spells it, in time that hides the digits.
    pub fn matches(&self, text: &str) -> bool {
        is_same_secret(&self.0, text.as_bytes())
    }
}

/// Whether `first` equals `second`, timed alike wherever they differ.
pub fn is_same_secret(first: &[u8], second: &[u8]) -> bool {
    first.len() == second.len() && first.iter().zip(second).fold(0, |differ, (x, y)| differ | (x ^ y)) == 0
}

impl fmt::Display for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "independent switches")]
pub struct Settings {
    /// Browsers type the page PIN; programs, the app password.
    pub is_pin_enabled: bool,
    /// How long a QR code link signs a browser in.
    pub link_life: LinkLife,
    /// Programs may sign in with the app password.
    pub has_app_password: bool,
    /// Kept while turned off; none until first turned on.
    pub app_password: Option<AppPassword>,
    pub has_autostart: bool,
    pub has_web_page: bool,
    pub port: u16,
    pub serves_with_lid_closed: bool,
    /// Lit screens go dark after this long without a key.
    pub screens_off: ScreensOff,
    /// How long a lost touch still counts as held.
    pub touch_delay: TouchDelay,
    pub has_mdns: bool,
    /// Unset in the file while it is the console's.
    pub date: DateFormat,
    /// Unset in the file while it is the console's.
    pub time: TimeFormat,
    /// The marks numbers are written with; the language's by default.
    pub number_format: NumberFormat,
    /// Debug options: the Debug page and `/:api/debug/`.
    pub is_debug: bool,
    /// Files may open NAND; only with `is_debug`.
    pub is_nand_on: bool,
    /// Opens NAND over the network; no page PIN equals it.
    pub nand_pin: Option<Pin>,
    /// Set by hand in an older version: answered as expired.
    pub retired_pin: Option<Pin>,
    pub theme: Theme,
    /// The web pages' colours; the browser's scheme by default.
    pub web_theme: WebTheme,
    /// The language of every text.
    pub language: Language,
    /// A change of tab slides both screens aside.
    pub has_tab_animation: bool,
    /// Shows CPU and RAM gauges in place of the date.
    pub has_status_marks: bool,
    /// The notification LED shows when the last job ends.
    pub has_job_led: bool,
    /// The keys the editor opens with.
    pub editor_keys: EditorKeys,
    /// How Files shows a folder.
    pub files: Layout,
    /// How Titles orders and filters its list.
    pub titles: View,
    /// How large the reader draws its text.
    pub reader: ReaderSize,
    /// The region whose copy of a game the Store shows.
    pub store_region: RegionFirst,
    /// What a launch does about the app's newest version.
    pub app_check: AppUpdates,
    /// The homebrew list is fetched at each launch.
    pub has_list_check: bool,
    /// The games table is fetched at each launch.
    pub has_games_check: bool,
    /// Room kept to undo deletes and replacements.
    pub undo_space: UndoSpace,
    /// The most Home's log shows.
    pub home_log: Level,
    /// The most the log screen shows; unset follows `is_debug`.
    pub system_log: Option<Level>,
    /// The keys that save a screenshot.
    pub screenshot_keys: ScreenshotKeys,
    /// How screenshots are saved.
    pub screenshots: Screenshots,
    /// Where screenshots are saved.
    pub screenshot_folder: Folder,
    /// Where the Music tab finds songs.
    pub music_folder: Folder,
    /// L and R reach the player under a closed lid.
    pub music_lid_keys: bool,
    /// Songs play in shuffled order.
    pub music_shuffle: bool,
    /// Whether a song or folder repeats.
    pub music_repeat: Repeat,
    /// Software volume, 0 to 100.
    pub music_volume: u8,
    /// Where the console is; none before the first check.
    pub zone: Option<Zone>,
    /// How transfers pace their socket calls from the start.
    pub io: Io,
    /// The memory the socket service gets at the next start.
    pub socket_service_bytes: u32,
    /// The start questions already answered.
    pub answered: Answered,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            is_pin_enabled: true,
            link_life: LinkLife::default(),
            has_app_password: false,
            app_password: None,
            has_autostart: true,
            has_web_page: true,
            port: PORTS[0],
            serves_with_lid_closed: true,
            screens_off: ScreensOff::default(),
            touch_delay: TouchDelay::default(),
            has_mdns: true,
            date: DateFormat::default(),
            time: TimeFormat::default(),
            number_format: NumberFormat::default(),
            is_debug: false,
            is_nand_on: false,
            nand_pin: None,
            retired_pin: None,
            theme: Theme::default(),
            web_theme: WebTheme::default(),
            language: Language::default(),
            has_tab_animation: true,
            has_status_marks: false,
            has_job_led: false,
            editor_keys: EditorKeys::default(),
            files: Layout::default(),
            titles: View::default(),
            reader: ReaderSize::default(),
            store_region: RegionFirst::default(),
            app_check: AppUpdates::default(),
            has_list_check: true,
            has_games_check: true,
            undo_space: UndoSpace::default(),
            home_log: Level::default(),
            system_log: None,
            screenshot_keys: ScreenshotKeys::default(),
            screenshots: Screenshots::default(),
            screenshot_folder: Folder::default(),
            music_folder: Folder::music(),
            music_lid_keys: true,
            music_shuffle: false,
            music_repeat: Repeat::Off,
            music_volume: DEFAULT_MUSIC_VOLUME,
            zone: None,
            io: MEASURED_IO,
            socket_service_bytes: SOCKET_SERVICE_BYTES,
            answered: Answered::default(),
        }
    }
}

impl Settings {
    /// Settings when none is set, with `console`'s formats.
    pub fn defaults(console: Formats) -> Settings {
        Settings { date: console.date, time: console.time, ..Settings::default() }
    }

    /// Bad values keep defaults; unset formats are `console`'s.
    pub fn parse(text: &str, console: Formats) -> Settings {
        registry::read(text, Settings::defaults(console))
    }

    /// The language and the marks its numbers are written with.
    pub fn locale(&self) -> Locale {
        Locale::new(self.language, self.number_format)
    }

    /// Whether `check` runs at each launch.
    pub fn is_checked_at_start(&self, check: Check) -> bool {
        match check {
            Check::App => self.app_check.downloads(),
            Check::List => self.has_list_check,
            Check::Games => self.has_games_check,
        }
    }

    /// The most the log screen and the web page show.
    pub fn system_log_level(&self) -> Level {
        self.system_log.unwrap_or(if self.is_debug { Level::Verbose } else { Level::Normal })
    }

    /// Whether a view shows `level`, so its lines are kept.
    pub fn wants(&self, level: Level) -> bool {
        self.home_log.shows(level) || self.system_log_level().shows(level)
    }

    /// Whether Files may open NAND.
    pub fn has_nand_access(&self) -> bool {
        self.is_debug && self.is_nand_on
    }

    /// The NAND PIN while NAND access is on.
    pub fn nand_access_pin(&self) -> Option<Pin> {
        self.nand_pin.filter(|_| self.has_nand_access())
    }

    /// The app password while it and the PIN are on.
    pub fn apps_password(&self) -> Option<AppPassword> {
        self.app_password.filter(|_| self.is_pin_enabled && self.has_app_password)
    }

    /// Makes each missing secret that is needed now.
    pub fn fill_secrets(
        &mut self,
        besides: &[Pin],
        mut random: impl FnMut(&mut [u8]) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.has_nand_access() && self.nand_pin.is_none() {
            let taken: Vec<Pin> = self.retired_pin.into_iter().chain(besides.iter().copied()).collect();
            self.nand_pin = Some(Pin::new_besides(&taken, &mut random)?);
        }
        if self.has_app_password && self.app_password.is_none() {
            self.app_password = Some(AppPassword::new(&mut random)?);
        }
        Ok(())
    }

    /// The settings file; formats equal to `console`'s stay unset.
    pub fn serialize(&self, console: Formats) -> String {
        registry::write(self, &Settings::defaults(console))
    }
}

#[cfg(test)]
mod tests;
