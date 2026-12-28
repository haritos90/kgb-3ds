//! What a game is, told finer than the table's kinds.

use super::Game;
use crate::catalog::{Listed, Platform};
use crate::region;

/// How the product code of a New 3DS title starts.
const NEW_3DS_CODE: &str = "KTR-";

/// The older system a row's `platform` names.
fn is_older_system(platform: Platform) -> bool {
    !matches!(platform, Platform::CardAndDownload | Platform::Card | Platform::Download)
}

/// The system a Virtual Console game's product code tells.
fn system_of(product: &str) -> Option<Platform> {
    let (_, letters) = region::game_code(product)?.rsplit_once('-')?;
    match letters.as_bytes() {
        [b'T', ..] => Some(Platform::Nes),
        [b'U', ..] => Some(Platform::SuperNes),
        [b'R', ..] => Some(Platform::GameBoy),
        [b'Q', ..] => Some(Platform::GameBoyColor),
        [b'G', ..] => Some(Platform::GameGear),
        // Other letters after P are the PC Engine's.
        [b'P', b'A', ..] => Some(Platform::GameBoyAdvance),
        _ => None,
    }
}

/// A row's kind and platform, by all that it tells.
pub(super) fn settled(kind: Listed, platform: Option<Platform>, product: &str) -> (Listed, Option<Platform>) {
    if platform.is_some_and(is_older_system) {
        return (Listed::VirtualConsole, platform);
    }
    let system = (kind == Listed::VirtualConsole).then(|| system_of(product)).flatten();
    (kind, system.or(platform))
}

/// Whether a title's product code needs a New 3DS.
pub(super) fn needs_new_3ds(product: &str) -> bool {
    product.starts_with(NEW_3DS_CODE)
}

/// What a person narrows the games to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameType {
    /// Every row of a kind.
    Kind(Listed),
    /// Games for every 3DS.
    AnyModel,
    /// Games that need a New 3DS.
    New3ds,
    /// An older system's games.
    System(Platform),
}

impl GameType {
    /// Those a person chooses from, in order.
    pub const ALL: [GameType; 12] = [
        GameType::AnyModel,
        GameType::New3ds,
        GameType::Kind(Listed::DsiWare),
        GameType::Kind(Listed::Demo),
        GameType::Kind(Listed::VirtualConsole),
        GameType::System(Platform::GameBoy),
        GameType::System(Platform::GameBoyColor),
        GameType::System(Platform::GameBoyAdvance),
        GameType::System(Platform::Nes),
        GameType::System(Platform::SuperNes),
        GameType::System(Platform::GameGear),
        GameType::System(Platform::PcEngine),
    ];

    /// Its word in kept files, such as `game` or `nes`.
    pub fn key(self) -> &'static str {
        match self {
            GameType::Kind(kind) => kind.key(),
            GameType::AnyModel => Listed::Game.key(),
            GameType::New3ds => "new_3ds",
            GameType::System(platform) => platform.key(),
        }
    }

    /// The type offered under `key`.
    pub fn of_key(key: &str) -> Option<GameType> {
        GameType::ALL.into_iter().find(|offered| offered.key() == key)
    }

    pub fn kind(self) -> Listed {
        match self {
            GameType::Kind(kind) => kind,
            GameType::AnyModel | GameType::New3ds => Listed::Game,
            GameType::System(_) => Listed::VirtualConsole,
        }
    }

    pub fn platform(self) -> Option<Platform> {
        if let GameType::System(platform) = self { Some(platform) } else { None }
    }

    /// Whether its games need a New 3DS; none for either.
    pub fn needs_new_3ds(self) -> Option<bool> {
        match self {
            GameType::AnyModel => Some(false),
            GameType::New3ds => Some(true),
            GameType::Kind(_) | GameType::System(_) => None,
        }
    }

    pub fn has(self, game: &Game) -> bool {
        game.kind == self.kind()
            && self.platform().is_none_or(|platform| game.store.platform == Some(platform))
            && self.needs_new_3ds().is_none_or(|needs| game.needs_new_3ds() == needs)
    }
}
