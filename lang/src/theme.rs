//! The themes of `ui/themes.tsv`: their keys and names.

use super::generated::{Label, THEME_KEYS, THEME_LABELS, Theme};

/// Keys of earlier releases, each with its key now.
const RENAMED: [(&str, &str); 1] = [("hacker", "winamp")];

impl Theme {
    /// The first column; settings start with it.
    pub const DEFAULT: Theme = Theme::ALL[0];

    /// The theme `word` names, by key or earlier key.
    pub fn from_key(word: &str) -> Option<Theme> {
        let key = RENAMED.iter().find(|(earlier, _)| *earlier == word).map_or(word, |(_, now)| now);
        Theme::ALL.into_iter().find(|theme| theme.key() == key)
    }

    /// The theme's column name, also its word in the settings.
    pub fn key(self) -> &'static str {
        THEME_KEYS[self as usize]
    }

    /// The label that names it.
    pub fn label(self) -> Label {
        THEME_LABELS[self as usize]
    }
}

impl Default for Theme {
    fn default() -> Theme {
        Theme::DEFAULT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_earlier_key_names_the_theme_it_became() {
        for theme in Theme::ALL {
            assert_eq!(Theme::from_key(theme.key()), Some(theme));
        }
        for (earlier, now) in RENAMED {
            assert!(Theme::ALL.iter().all(|theme| theme.key() != earlier), "{earlier} is a key again");
            assert_eq!(Theme::from_key(earlier).map(Theme::key), Some(now));
        }
        assert_eq!(Theme::from_key("hacker").map(Theme::key), Some("winamp"));
        assert_eq!((Theme::from_key("Winamp"), Theme::from_key("")), (None, None));
    }
}
