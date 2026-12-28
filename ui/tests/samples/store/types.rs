//! Games of every type: their tags, cards and View's names.

use ui::lang::Label;
use ui::model::{BottomScreen, GameDetail, Pair, StoreFilter, StoreItem, StoreRow, StoreSection, TopScreen};

use super::super::title_pages::{group, properties_top};
use super::super::{own, text};
use super::Listing;
use super::games::{self, GAMES, RELEASED, Sample};

/// A game and its list tag, if any.
type Tagged = (&'static Sample, Option<Label>);

/// Plain 3DS games among others, the longest name tagged.
const MIXED: [Tagged; 8] = [
    (&GAMES[0], None),
    (&GAMES[1], Some(Label::TagGba)),
    (&GAMES[3], None),
    (&GAMES[4], Some(Label::TagGb)),
    (&GAMES[6], Some(Label::TagDsiware)),
    (&GAMES[7], Some(Label::TagNew3ds)),
    (&RELEASED[2], Some(Label::TagDemo)),
    (&RELEASED[0], None),
];

/// The other older systems, the longest name among them.
const SYSTEMS: [Tagged; 8] = [
    (&GAMES[0], Some(Label::TagGbc)),
    (&GAMES[1], Some(Label::TagNes)),
    (&GAMES[2], None),
    (&GAMES[5], Some(Label::TagGg)),
    (&GAMES[7], Some(Label::TagSnes)),
    (&RELEASED[1], Some(Label::TagPce)),
    (&RELEASED[3], Some(Label::TagSnes)),
    (&RELEASED[6], Some(Label::TagNew3ds)),
];

/// View's types after All, in its order.
pub(super) const TYPES: [Label; 12] = [
    Label::TitleTypeGame,
    Label::PlatformNew3ds,
    Label::TitleTypeDsiware,
    Label::TitleTypeDemo,
    Label::TitleTypeVirtualConsole,
    Label::PlatformGameBoy,
    Label::PlatformGameBoyColor,
    Label::PlatformGameBoyAdvance,
    Label::PlatformNes,
    Label::PlatformSuperNes,
    Label::PlatformGameGear,
    Label::PlatformPcEngine,
];

fn list(rows: &[Tagged], cursor: usize) -> Listing {
    let row =
        |(game, tag): &Tagged| StoreRow { platform: tag.map_or_default(text), ..games::row(game, own(game.publisher)) };
    Listing { rows: rows.iter().map(row).collect(), ..games::list(cursor) }
}

/// The card of `game`, of type `kind` for `platform`.
fn card(game: &Sample, (kind, platform): (Label, Label), product: &str) -> BottomScreen {
    let card = GameDetail { kind: text(kind), platform: text(platform), product: own(product), ..games::card(game) };
    super::panel((StoreSection::Games, StoreFilter::All), Some(StoreItem::Game(card)), "1 of 4,182")
}

/// Details of a Game Boy Advance Virtual Console game.
fn details_gba() -> TopScreen {
    let game = games::card(&GAMES[1]);
    let fact = |label, value: &str| Pair::new(text(label), value);
    let about = vec![
        fact(Label::FactPublisher, &game.publisher),
        fact(Label::FactType, &text(Label::TitleTypeVirtualConsole)),
        fact(Label::FactSystem, &text(Label::PlatformGameBoyAdvance)),
        fact(Label::FactGenre, &game.tags.join(", ")),
        fact(Label::FactLanguages, &game.languages),
        fact(Label::FactReleased, &game.day),
        fact(Label::FactRegion, &game.region),
        fact(Label::FactProduct, "CTR-N-PAHE"),
        fact(Label::FactLatestUpdate, "—"),
        fact(Label::FactLatestDlc, "—"),
    ];
    let here = vec![
        fact(Label::FactStatus, &text(game.standing.label())),
        fact(Label::FactTitleId, &game.title_id),
        fact(Label::FactAdded, &game.added),
        fact(Label::FactDownload, &text(Label::ValueNotOffered)),
    ];
    properties_top(&[group(Label::GroupGame, about), group(Label::GroupHere, here)], 0)
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("store-games-list-tags", list(&MIXED, 2).top()),
        ("store-games-list-tags-long", list(&MIXED, 5).top()),
        ("store-games-list-systems", list(&SYSTEMS, 0).top()),
        ("store-games-details-gba", details_gba()),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let console = |platform| (Label::TitleTypeVirtualConsole, platform);
    let new_3ds = (Label::TitleTypeGame, Label::PlatformNew3ds);
    let dsiware = (Label::TitleTypeDsiware, Label::TitleTypeDsiware);
    let demo = (Label::TitleTypeDemo, Label::Platform3ds);
    vec![
        ("store-games-card-gba", card(&GAMES[1], console(Label::PlatformGameBoyAdvance), "CTR-N-PAHE")),
        ("store-games-card-new-3ds", card(&GAMES[7], new_3ds, "KTR-P-CLAE")),
        ("store-games-card-dsiware", card(&GAMES[3], dsiware, "TWL-N-KISP")),
        ("store-games-card-demo", card(&RELEASED[2], demo, "CTR-N-DNFJ")),
    ]
}
