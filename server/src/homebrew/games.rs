//! Where a launcher keeps games and their saves.

/// What a launcher's folder holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Holds {
    DsGames,
    /// Software only a DSi runs.
    DsiWare,
    GbaGames,
}

/// A value in a launcher's file.
#[derive(Clone, Copy, Debug)]
pub struct Reading {
    pub file: &'static str,
    /// `name` or `[section]name`; none takes the whole text.
    pub key: Option<&'static str>,
}

/// Turns a saves folder on while its value is `on`.
#[derive(Clone, Copy, Debug)]
pub struct Switch {
    pub reading: Reading,
    /// A missing value counts as on.
    pub on: &'static str,
}

/// Saves: in `folder` while its switch is on, else beside.
#[derive(Clone, Copy, Debug)]
pub struct SavesRule {
    /// Relative: inside each game's folder.
    pub folder: &'static str,
    pub switch: Option<Switch>,
}

/// A launcher's folder of games.
#[derive(Clone, Copy, Debug)]
pub struct GameFolder {
    pub holds: Holds,
    /// Used until the launcher's own file names one.
    pub default: &'static str,
    pub reading: Option<Reading>,
    pub saves: SavesRule,
}
