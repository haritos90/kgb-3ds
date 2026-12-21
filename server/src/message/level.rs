//! How much a line matters; views show up to one.

/// A message's level, the most needed first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    /// What a start states, awaited results, warnings and errors.
    Key,
    /// Routine lines.
    #[default]
    Normal,
    /// Statistics, requests, lookups, checks that found nothing new.
    Verbose,
}

impl Level {
    /// Every level, in list order.
    pub const ALL: [Level; 3] = [Level::Key, Level::Normal, Level::Verbose];

    /// Whether a view at this level shows `line`.
    pub fn shows(self, line: Level) -> bool {
        line as u8 <= self as u8
    }

    /// Its word in the settings file and the API.
    pub fn name(self) -> &'static str {
        match self {
            Level::Key => "key",
            Level::Normal => "normal",
            Level::Verbose => "verbose",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_shows_its_level_and_the_ones_above() {
        let shown = |view: Level| Level::ALL.into_iter().filter(|line| view.shows(*line)).collect::<Vec<_>>();
        assert_eq!(shown(Level::Key), [Level::Key]);
        assert_eq!(shown(Level::Normal), [Level::Key, Level::Normal]);
        assert_eq!(shown(Level::Verbose), Level::ALL);
        assert_eq!(Level::default(), Level::Normal);
    }
}
