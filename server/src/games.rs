//! The games table on the card, browsed window by window.

pub mod check;
mod facts;
mod game_type;
mod index;
mod lookup;
mod making;
mod marks;
pub mod play_later;
mod query;
mod row;
mod scan;
mod search;
#[cfg(test)]
pub(crate) mod tests;

use crate::catalog::{Genre, Known, Listed, Platform, Store};
use crate::region;
use crate::time;

#[cfg(test)]
pub(crate) use self::facts::tests::{known, table as known_table};
pub use self::facts::{Fact, Facts};
pub use self::game_type::GameType;
pub use self::index::{Catalogue, LOAD_MAX_BYTES, Loaded, find, glance};
pub use self::lookup::lookup;
pub use self::making::{TABLE_MAX_BYTES, build, build_scratch_bytes};
pub use self::marks::RowMarks;
pub use self::query::{Counts, Matches, Reading, Shown, query_scratch_bytes};
pub use self::search::{Overtaken, SearchFs};

/// The longest line read; a longer row is skipped.
pub const LINE_MAX_BYTES: usize = 1024;
/// The most rows read; later rows are skipped.
pub const ROWS_MAX: usize = u16::MAX as usize;
/// Bytes read from the card at a time.
pub const CHUNK_BYTES: usize = 16 << 10;
/// Regions a person may put first; the others follow so.
pub const REGIONS_FIRST: [&str; 3] = ["USA", "EUR", "JPN"];

/// What the card holds of the games table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// No table: there is nothing to browse.
    NoTable,
    /// A table without a fresh index; `build` makes one.
    Unindexed,
    Ready(Catalogue),
}

/// Which rows a query keeps and how it orders them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Query {
    /// The kinds kept; none keeps every kind, add-ons too.
    pub kinds: Vec<Listed>,
    /// The platforms kept; none keeps every row.
    pub platforms: Vec<Platform>,
    /// New 3DS games alone or others; none keeps both.
    pub needs_new_3ds: Option<bool>,
    pub genre: Option<Genre>,
    /// Region codes from `region::CODES`; none keeps every row.
    pub regions: Vec<&'static str>,
    /// One copy per game: installed, listed, else by region.
    pub is_one_per_game: bool,
    /// The region code whose copy leads, such as `EUR`.
    pub region_first: Option<&'static str>,
    pub presence: Presence,
    /// Words each found in the name or the publisher.
    pub text: String,
    pub sort: Sort,
}

/// Whether rows of installed titles are kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Presence {
    #[default]
    Any,
    Installed,
    NotInstalled,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sort {
    pub key: SortKey,
    pub is_descending: bool,
}

/// Rows without the value follow the others, either way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortKey {
    #[default]
    Name,
    Publisher,
    Released,
}

impl SortKey {
    pub const ALL: [SortKey; 3] = [SortKey::Name, SortKey::Publisher, SortKey::Released];
}

/// Title IDs, sorted to look up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TitleIds {
    ids: Vec<u64>,
}

impl TitleIds {
    pub fn new(ids: impl IntoIterator<Item = u64>) -> TitleIds {
        let mut ids: Vec<u64> = ids.into_iter().collect();
        ids.sort_unstable();
        ids.dedup();
        ids.shrink_to_fit();
        TitleIds { ids }
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn contains(&self, id: u64) -> bool {
        self.ids.binary_search(&id).is_ok()
    }

    /// The bytes it holds besides its own size.
    pub fn bytes(&self) -> usize {
        self.ids.capacity() * size_of::<u64>()
    }
}

/// One row of the table: what lines and cards show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub id: u64,
    pub kind: Listed,
    /// The newest update's and DLC's versions.
    pub known: Known,
    /// Seconds from 1970 to midnight of the release day.
    pub released: Option<u64>,
    pub store: Store,
    pub name: String,
    pub publisher: String,
    /// Such as `CTR-P-AMKE`; empty without one.
    pub product: String,
    /// The region its product code names, such as `EUR`.
    pub region: Option<&'static str>,
}

impl Game {
    pub fn year(&self) -> Option<i64> {
        self.released.map(time::year)
    }

    pub fn needs_new_3ds(&self) -> bool {
        game_type::needs_new_3ds(&self.product)
    }

    /// Alike for a game's regional copies, such as `CTR-P-AMK`.
    pub fn game_code(&self) -> Option<&str> {
        region::game_code(&self.product)
    }
}
