//! A game as its row, card and Details show it.

use server::catalog::{Genre, Listed};
use server::games::Game;
use server::store::SortKey;
use server::time::DateFormat;
use server::title_id;
use server::version::Version;
use ui::Label;
use ui::model::{FactGroup, GameDetail, Standing, StoreRow};

use super::card::known;
use super::reading::Line;
use crate::language;
use crate::nav::fact_page::{NONE, fact, group};
use crate::nav::titles::facts::{self, genre_label, system_label};

pub fn kind_label(kind: Listed) -> Label {
    match kind {
        Listed::Game => Label::TitleTypeGame,
        Listed::VirtualConsole => Label::TitleTypeVirtualConsole,
        Listed::DsiWare => Label::TitleTypeDsiware,
        Listed::Demo => Label::TitleTypeDemo,
        Listed::Addon => Label::TitleTypeDlc,
    }
}

/// Where the game stands; `has_table` tells dropped from unlisted.
fn standing(line: &Line, has_table: bool) -> Standing {
    let row = &line.row;
    match (row.is_installed(), row.game()) {
        (true, _) => Standing::Installed,
        (false, None) if has_table => Standing::Missing,
        (false, _) if line.is_listed() => Standing::Listed,
        (false, _) if line.is_unmarked => Standing::Unknown,
        (false, _) => Standing::Absent,
    }
}

fn day(seconds: Option<u64>, date: DateFormat) -> String {
    seconds.map_or_default(|seconds| language::date(seconds, date))
}

fn region(game: Option<&Game>) -> String {
    game.and_then(|game| game.region).unwrap_or_default().to_string()
}

/// The row's name, mark, region, and its sort's fact.
pub fn row(line: &Line, has_table: bool, sort: SortKey, date: DateFormat) -> StoreRow {
    let game = line.row.game();
    let detail = match sort {
        SortKey::Added => day(line.added, date),
        SortKey::Released => day(game.and_then(|game| game.released), date),
        _ => game.map_or_default(|game| game.publisher.clone()),
    };
    let (name, standing) = (line.row.name().to_string(), standing(line, has_table));
    StoreRow { name, standing, detail, region: region(game), ..StoreRow::default() }
}

/// A Virtual Console game's system, then the genres.
fn tags(game: &Game) -> Vec<String> {
    let system = game.store.platform.and_then(system_label);
    let genres = game.store.genres().map(|genre: Genre| genre_label(genre));
    system.into_iter().chain(genres).map(language::string).collect()
}

pub fn detail(line: &Line, has_table: bool, date: DateFormat) -> GameDetail {
    let game = line.row.game();
    let languages = |game: &Game| -> Vec<&str> { game.store.languages().collect() };
    GameDetail {
        name: line.row.name().to_string(),
        publisher: game.map_or_default(|game| game.publisher.clone()),
        kind: game.map_or_default(|game| language::string(kind_label(game.kind))),
        tags: game.map_or_default(tags),
        region: region(game),
        product: game.map_or_default(|game| game.product.clone()),
        day: day(game.and_then(|game| game.released), date),
        languages: game.map_or_default(|game| language::current().join(Label::ListPair, &languages(game))),
        standing: standing(line, has_table),
        title_id: title_id::hex(line.row.id()).to_string(),
        added: day(line.added, date),
    }
}

/// What the table says of `game`.
fn about(game: &Game, detail: &GameDetail) -> FactGroup {
    let newest =
        |version: Option<u16>| version.map_or_else(|| NONE.to_string(), |value| Version::of_title(value).to_string());
    let mut store = facts::store(game.store);
    // How it was sold goes beside its type.
    store.rotate_right(1);
    let head = [known(Label::FactPublisher, &detail.publisher), known(Label::FactType, &detail.kind)];
    let release = [
        known(Label::FactReleased, &detail.day),
        known(Label::FactRegion, &detail.region),
        known(Label::FactProduct, &detail.product),
        fact(Label::FactLatestUpdate, newest(game.known.update)),
        fact(Label::FactLatestDlc, newest(game.known.dlc)),
    ];
    group(Label::GroupGame, head.into_iter().chain(store).chain(release).collect())
}

/// The game by the table, then on this console.
pub fn groups(line: &Line, detail: &GameDetail) -> Vec<FactGroup> {
    let added = (!detail.added.is_empty()).then(|| fact(Label::FactAdded, detail.added.as_str()));
    let ids = [
        fact(Label::FactStatus, language::text(detail.standing.label())),
        fact(Label::FactTitleId, detail.title_id.as_str()),
    ];
    let download = fact(Label::FactDownload, language::text(Label::ValueNotOffered));
    let here = group(Label::GroupHere, ids.into_iter().chain(added).chain([download]).collect());
    line.row.game().map(|game| about(game, detail)).into_iter().chain([here]).collect()
}
