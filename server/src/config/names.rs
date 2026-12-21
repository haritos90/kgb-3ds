//! The words listed values have in the settings file.

use lang::{Label, Language, NumberFormat, Theme};

use super::field::{Listed, Spelled};
use super::updates::FormerCheck;
use super::{
    AppUpdates, EditorKeys, Filter, LinkLife, Repeat, ScreensOff, ScreenshotKeys, Screenshots, SortKey, TouchDelay,
    UndoSpace, WebTheme,
};
use crate::message::level::Level;
use crate::time::{DateFormat, TimeFormat};

/// What a closed lid does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lid {
    Serve,
    Sleep,
}

impl Lid {
    pub fn of(keeps_serving: bool) -> Lid {
        if keeps_serving { Lid::Serve } else { Lid::Sleep }
    }

    pub fn keeps_serving(self) -> bool {
        self == Lid::Serve
    }
}

/// Which way an order runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Direction {
    Ascending,
    Descending,
}

impl Direction {
    pub fn of(is_descending: bool) -> Direction {
        if is_descending { Direction::Descending } else { Direction::Ascending }
    }

    pub fn is_descending(self) -> bool {
        self == Direction::Descending
    }
}

impl Listed for Lid {
    const VALUES: &'static [Lid] = &[Lid::Serve, Lid::Sleep];

    fn name(self) -> &'static str {
        match self {
            Lid::Serve => "serve",
            Lid::Sleep => "sleep",
        }
    }
}

impl Listed for Direction {
    const VALUES: &'static [Direction] = &[Direction::Ascending, Direction::Descending];

    fn name(self) -> &'static str {
        match self {
            Direction::Ascending => "ascending",
            Direction::Descending => "descending",
        }
    }
}

impl Listed for Theme {
    const VALUES: &'static [Theme] = &Theme::ALL;

    fn name(self) -> &'static str {
        self.key()
    }

    fn named(word: &str) -> Option<Theme> {
        Theme::from_key(word)
    }
}

impl Listed for WebTheme {
    const VALUES: &'static [WebTheme] = &WebTheme::ALL;

    fn name(self) -> &'static str {
        self.key()
    }

    fn named(word: &str) -> Option<WebTheme> {
        WebTheme::from_key(word)
    }
}

impl Listed for FormerCheck {
    const VALUES: &'static [FormerCheck] = &FormerCheck::ALL;

    fn name(self) -> &'static str {
        match self {
            FormerCheck::Off => "off",
            FormerCheck::Start => "start",
            FormerCheck::Daily => "daily",
            FormerCheck::Weekly => "weekly",
        }
    }
}

impl Listed for AppUpdates {
    const VALUES: &'static [AppUpdates] = &AppUpdates::ALL;

    fn name(self) -> &'static str {
        match self {
            AppUpdates::Off => "off",
            AppUpdates::Download => "download",
            AppUpdates::Install => "install",
        }
    }

    /// A former check's word reads as its nearest value.
    fn named(word: &str) -> Option<AppUpdates> {
        let own = AppUpdates::VALUES.iter().copied().find(|value| value.name() == word);
        own.or_else(|| FormerCheck::named(word).map(AppUpdates::of_check))
    }
}

impl Listed for UndoSpace {
    const VALUES: &'static [UndoSpace] = &UndoSpace::ALL;

    /// Megabytes, or off.
    fn name(self) -> &'static str {
        self.word()
    }
}

impl Listed for LinkLife {
    const VALUES: &'static [LinkLife] = &LinkLife::ALL;

    /// Minutes.
    fn name(self) -> &'static str {
        self.word()
    }
}

impl Listed for ScreensOff {
    const VALUES: &'static [ScreensOff] = &ScreensOff::ALL;

    /// Minutes, or never.
    fn name(self) -> &'static str {
        match self {
            ScreensOff::Never => "never",
            ScreensOff::OneMinute => "1",
            ScreensOff::FiveMinutes => "5",
            ScreensOff::FifteenMinutes => "15",
        }
    }
}

impl Listed for TouchDelay {
    const VALUES: &'static [TouchDelay] = &TouchDelay::ALL;

    /// Seconds, or off.
    fn name(self) -> &'static str {
        self.word()
    }
}

impl Listed for Screenshots {
    const VALUES: &'static [Screenshots] = &[Screenshots::Merged, Screenshots::Apart];

    fn name(self) -> &'static str {
        match self {
            Screenshots::Merged => "merged",
            Screenshots::Apart => "apart",
        }
    }
}

impl Listed for ScreenshotKeys {
    const VALUES: &'static [ScreenshotKeys] = &[ScreenshotKeys::XAndY, ScreenshotKeys::ZlAndZr];

    fn name(self) -> &'static str {
        match self {
            ScreenshotKeys::XAndY => "xy",
            ScreenshotKeys::ZlAndZr => "zlzr",
        }
    }
}

impl Listed for EditorKeys {
    const VALUES: &'static [EditorKeys] = &[EditorKeys::Standard, EditorKeys::Vim];

    fn name(self) -> &'static str {
        match self {
            EditorKeys::Standard => "standard",
            EditorKeys::Vim => "vim",
        }
    }
}

impl Listed for DateFormat {
    const VALUES: &'static [DateFormat] = &DateFormat::ALL;

    fn name(self) -> &'static str {
        self.pattern()
    }
}

impl Listed for TimeFormat {
    const VALUES: &'static [TimeFormat] = &TimeFormat::ALL;

    fn name(self) -> &'static str {
        self.pattern()
    }
}

impl Listed for NumberFormat {
    const VALUES: &'static [NumberFormat] = &NumberFormat::ALL;

    fn name(self) -> &'static str {
        match self {
            NumberFormat::ByLanguage => "language",
            NumberFormat::CommaPoint => "comma_point",
            NumberFormat::PointComma => "point_comma",
            NumberFormat::SpaceComma => "space_comma",
            NumberFormat::ApostrophePoint => "apostrophe_point",
            NumberFormat::SpacePoint => "space_point",
            NumberFormat::NonePoint => "none_point",
            NumberFormat::NoneComma => "none_comma",
        }
    }
}

impl Listed for Language {
    const VALUES: &'static [Language] = &Language::ALL;

    fn name(self) -> &'static str {
        self.code()
    }
}

impl Listed for SortKey {
    const VALUES: &'static [SortKey] = &[SortKey::Name, SortKey::Size, SortKey::Date];

    fn name(self) -> &'static str {
        match self {
            SortKey::Name => "name",
            SortKey::Size => "size",
            SortKey::Date => "date",
        }
    }
}

impl Listed for Filter {
    const VALUES: &'static [Filter] = &Filter::ALL;

    fn name(self) -> &'static str {
        match self {
            Filter::All => "all",
            Filter::Games => "games",
            Filter::DsGames => "ds",
            Filter::GbaGames => "gba",
            Filter::RetroGames => "retro",
            Filter::System => "system",
            Filter::Homebrew => "homebrew",
        }
    }
}

impl Listed for Level {
    const VALUES: &'static [Level] = &Level::ALL;

    fn name(self) -> &'static str {
        Level::name(self)
    }
}

impl Listed for Repeat {
    const VALUES: &'static [Repeat] = &Repeat::ALL;

    fn name(self) -> &'static str {
        match self {
            Repeat::Off => "off",
            Repeat::Folder => "folder",
            Repeat::Song => "song",
        }
    }
}

/// By language by name; other formats read as their sample.
pub(super) fn number_texts(format: NumberFormat) -> Option<Spelled> {
    let by_language = Spelled { row: Label::ValueByLanguage, ..Spelled::plain(Label::SettingListByLanguage) };
    (format == NumberFormat::ByLanguage).then_some(by_language)
}

/// A log level's labels on its row, list and card.
pub(super) fn level_texts(level: Level) -> Spelled {
    match level {
        Level::Key => Spelled { row: Label::ValueKey, ..Spelled::plain(Label::SettingPreviewKey) },
        Level::Normal => Spelled { row: Label::ValueNormal, ..Spelled::plain(Label::SettingPreviewNormal) },
        Level::Verbose => Spelled { row: Label::ValueVerbose, ..Spelled::plain(Label::SettingPreviewVerbose) },
    }
}
