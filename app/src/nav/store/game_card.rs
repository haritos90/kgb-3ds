//! A game as its row, card and Details show it.

use server::catalog::{Listed, Platform};
use server::games::{Game, GameType};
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

fn kind_label(kind: Listed) -> Label {
    match kind {
        Listed::Game => Label::TitleTypeGame,
        Listed::VirtualConsole => Label::TitleTypeVirtualConsole,
        Listed::DsiWare => Label::TitleTypeDsiware,
        Listed::Demo => Label::TitleTypeDemo,
        Listed::Addon => Label::TitleTypeDlc,
    }
}

/// A type's name among the choices.
pub fn type_label(chosen: GameType) -> Label {
    match chosen {
        GameType::Kind(kind) => kind_label(kind),
        GameType::New3ds => Label::PlatformNew3ds,
        GameType::System(platform) => system_label(platform).unwrap_or(Label::TitleTypeVirtualConsole),
    }
}

/// What a game runs on; none when untold.
fn platform_label(game: &Game) -> Option<Label> {
    match game.kind {
        Listed::VirtualConsole => game.store.platform.and_then(system_label),
        Listed::DsiWare => Some(Label::TitleTypeDsiware),
        _ if game.needs_new_3ds() => Some(Label::PlatformNew3ds),
        Listed::Game | Listed::Demo | Listed::Addon => Some(Label::Platform3ds),
    }
}

/// An older system's short name.
fn system_tag(platform: Platform) -> Option<Label> {
    match platform {
        Platform::Nes => Some(Label::TagNes),
        Platform::SuperNes => Some(Label::TagSnes),
        Platform::GameBoy => Some(Label::TagGb),
        Platform::GameBoyColor => Some(Label::TagGbc),
        Platform::GameBoyAdvance => Some(Label::TagGba),
        Platform::GameGear => Some(Label::TagGg),
        Platform::PcEngine => Some(Label::TagPce),
        Platform::CardAndDownload | Platform::Card | Platform::Download => None,
    }
}

/// Tag in the list; plain 3DS games have none.
fn tag(game: &Game) -> Option<Label> {
    match game.kind {
        Listed::VirtualConsole => game.store.platform.and_then(system_tag),
        Listed::DsiWare => Some(Label::TagDsiware),
        Listed::Demo => Some(Label::TagDemo),
        Listed::Game | Listed::Addon => game.needs_new_3ds().then_some(Label::TagNew3ds),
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

/// The row's name, tag, mark, region, and its sort's fact.
pub fn row(line: &Line, has_table: bool, sort: SortKey, date: DateFormat) -> StoreRow {
    let game = line.row.game();
    let detail = match sort {
        SortKey::Added => day(line.added, date),
        SortKey::Released => day(game.and_then(|game| game.released), date),
        _ => game.map_or_default(|game| game.publisher.clone()),
    };
    let (name, standing) = (line.row.name().to_string(), standing(line, has_table));
    let platform = game.and_then(tag).map_or_default(language::string);
    StoreRow { name, standing, detail, region: region(game), platform, ..StoreRow::default() }
}

pub fn detail(line: &Line, has_table: bool, date: DateFormat) -> GameDetail {
    let game = line.row.game();
    let languages = |game: &Game| -> Vec<&str> { game.store.languages().collect() };
    GameDetail {
        name: line.row.name().to_string(),
        publisher: game.map_or_default(|game| game.publisher.clone()),
        kind: game.map_or_default(|game| language::string(kind_label(game.kind))),
        platform: game.and_then(platform_label).map_or_default(language::string),
        tags: game.map_or_default(|game| game.store.genres().map(genre_label).map(language::string).collect()),
        region: region(game),
        product: game.map_or_default(|game| game.product.clone()),
        day: day(game.and_then(|game| game.released), date),
        languages: game.map_or_default(|game| language::current().join(Label::ListPair, &languages(game))),
        standing: standing(line, has_table),
        title_id: title_id::hex(line.row.id()).to_string(),
        added: day(line.added, date),
        rating: String::new(),
        collection: String::new(),
    }
}

/// What the table says of `game`.
fn about(game: &Game, detail: &GameDetail) -> FactGroup {
    let newest =
        |version: Option<u16>| version.map_or_else(|| NONE.to_string(), |value| Version::of_title(value).to_string());
    let mut store = facts::store(game.store);
    // How it was sold goes beside its type.
    store.rotate_right(1);
    let mut out = vec![known(Label::FactPublisher, &detail.publisher), known(Label::FactType, &detail.kind)];
    out.extend(store);
    out.extend([
        known(Label::FactReleased, &detail.day),
        known(Label::FactRegion, &detail.region),
        known(Label::FactProduct, &detail.product),
        fact(Label::FactLatestUpdate, newest(game.known.update)),
        fact(Label::FactLatestDlc, newest(game.known.dlc)),
    ]);
    group(Label::GroupGame, out)
}

/// The game by the table, then on this console.
pub fn groups(line: &Line, detail: &GameDetail) -> Vec<FactGroup> {
    let mut here_facts = vec![
        fact(Label::FactStatus, language::text(detail.standing.label())),
        fact(Label::FactTitleId, detail.title_id.as_str()),
    ];
    if !detail.added.is_empty() {
        here_facts.push(fact(Label::FactAdded, detail.added.as_str()));
    }
    here_facts.push(fact(Label::FactDownload, language::text(Label::ValueNotOffered)));
    let here = group(Label::GroupHere, here_facts);
    let mut out = Vec::new();
    if let Some(game) = line.row.game() {
        out.push(about(game, detail));
    }
    out.push(here);
    out
}
