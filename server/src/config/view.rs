//! How the Titles list is shown: order, filter and columns.

use super::order::Order;

/// Which titles the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    /// 3DS games and their Virtual Console titles.
    Games,
    DsGames,
    GbaGames,
    /// Older systems' game files.
    RetroGames,
    System,
    Homebrew,
}

impl Filter {
    pub const ALL: [Filter; 7] = [
        Filter::All,
        Filter::Games,
        Filter::DsGames,
        Filter::GbaGames,
        Filter::RetroGames,
        Filter::System,
        Filter::Homebrew,
    ];
}

/// What a title row shows besides its icon and name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "independent switches")]
pub struct Columns {
    /// Game, update and DLC letters, or a homebrew's form.
    pub has_parts: bool,
    /// A game's region.
    pub has_regions: bool,
    /// A homebrew's version, or a file's day.
    pub has_versions: bool,
    pub has_sizes: bool,
}

impl Default for Columns {
    fn default() -> Columns {
        Columns { has_parts: true, has_regions: true, has_versions: true, has_sizes: true }
    }
}

/// How the list is shown: its order, filter and columns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub order: Order,
    pub filter: Filter,
    pub columns: Columns,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_start_with_every_column() {
        assert_eq!(View::default(), View { order: Order::default(), filter: Filter::All, columns: Columns::default() });
        assert!(Columns::default().has_parts && Columns::default().has_sizes);
    }
}
