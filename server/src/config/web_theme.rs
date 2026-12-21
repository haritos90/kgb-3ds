//! The pages' theme: the browser's, or one of the table.

use lang::{Label, Theme};

/// The word that leaves the pages to the browser's scheme.
pub const BROWSER: &str = "browser";
const COUNT: usize = Theme::ALL.len() + 1;

/// The colours the web pages take.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WebTheme {
    /// Light or dark, as the browser prefers.
    #[default]
    Browser,
    Theme(Theme),
}

impl WebTheme {
    /// The browser's first, then the table's themes in order.
    pub const ALL: [WebTheme; COUNT] = {
        let mut all = [WebTheme::Browser; COUNT];
        let mut at = 0;
        while at < Theme::ALL.len() {
            all[at + 1] = WebTheme::Theme(Theme::ALL[at]);
            at += 1;
        }
        all
    };

    /// Its word in the settings file and on the pages.
    pub fn key(self) -> &'static str {
        match self {
            WebTheme::Browser => BROWSER,
            WebTheme::Theme(theme) => theme.key(),
        }
    }

    /// The table's theme it names; none for the browser's.
    pub fn theme(self) -> Option<Theme> {
        match self {
            WebTheme::Browser => None,
            WebTheme::Theme(theme) => Some(theme),
        }
    }

    /// The value `key` names, earlier theme words too.
    pub fn from_key(key: &str) -> Option<WebTheme> {
        if key == BROWSER { Some(WebTheme::Browser) } else { Theme::from_key(key).map(WebTheme::Theme) }
    }

    /// The label that names it, shared with the console's themes.
    pub fn label(self) -> Label {
        match self {
            WebTheme::Browser => Label::ValueFollowBrowser,
            WebTheme::Theme(theme) => theme.label(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_of_the_table_is_offered_after_the_browser() {
        assert_eq!(WebTheme::ALL[0], WebTheme::default());
        let themes: Vec<Option<Theme>> = WebTheme::ALL[1..].iter().map(|theme| theme.theme()).collect();
        assert_eq!(themes, Theme::ALL.map(Some));
        assert_eq!(WebTheme::Browser.theme(), None);
        for theme in WebTheme::ALL {
            assert_eq!(WebTheme::from_key(theme.key()), Some(theme), "{}", theme.key());
        }
        assert_eq!(WebTheme::from_key("hacker").map(WebTheme::key), Some("winamp"));
        assert_eq!(WebTheme::from_key("Dark"), None);
        assert_eq!(WebTheme::from_key(""), None);
        assert_eq!(WebTheme::Theme(Theme::DEFAULT).label(), Theme::DEFAULT.label());
    }
}
