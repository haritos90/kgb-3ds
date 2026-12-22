//! Facts about four apps that the homebrew table lacks.

use super::games::{GameFolder, Holds, Reading, SavesRule, Switch};
use super::standing::is_same_text;

/// Luma3DS, which reports its own version while it runs.
pub const LUMA: &str = "Luma3DS";
/// Its file, or another program's while Luma3DS is not running.
pub const BOOT_FIRM: &str = "/boot.firm";

/// FIRMs that carry their version, and the text before it.
pub const MARKED_FIRMS: [(&str, &str); 1] = [("GodMode9", "GodMode9 v")];

/// open_agb_firm's file, dated only.
pub const AGB_FIRM_FILE: &str = "open_agb_firm.firm";

const TWILIGHT: &str = "TWiLight Menu++";
/// The title TWiLight Menu++ installs.
pub const TWILIGHT_TITLE: u64 = 0x0004_8004_5352_4C41;
/// The file with its version, and the text before.
pub const TWILIGHT_VERSION: (&str, &str) = ("/_nds/TWiLightMenu/settings.srldr", "v");
/// Its settings, which also name the last-run game.
pub const TWILIGHT_SETTINGS: &str = "/_nds/TWiLightMenu/settings.ini";

/// open_agb_firm's games.
pub const GBA_GAMES: GameFolder = GameFolder {
    holds: Holds::GbaGames,
    default: "/gba",
    reading: Some(Reading { file: "/3ds/open_agb_firm/lastdir.txt", key: None }),
    saves: SavesRule {
        folder: "/3ds/open_agb_firm/saves",
        switch: Some(Switch {
            reading: Reading { file: "/3ds/open_agb_firm/config.ini", key: Some("[general]useSavesFolder") },
            on: "true",
        }),
    },
};

/// TWiLight Menu++'s games, and its DSi software.
pub const DS_GAMES: GameFolder = GameFolder {
    holds: Holds::DsGames,
    default: "/roms/nds",
    reading: Some(Reading { file: TWILIGHT_SETTINGS, key: Some("ROM_FOLDER") }),
    saves: INSIDE_GAMES,
};
pub const DSIWARE: GameFolder =
    GameFolder { holds: Holds::DsiWare, default: "/roms/dsi", reading: None, saves: INSIDE_GAMES };
/// A folder of saves inside each game folder.
const INSIDE_GAMES: SavesRule = SavesRule { folder: "saves", switch: None };

/// The title the app `name` installs, when known here.
pub(super) fn title_of(name: &str) -> Option<u64> {
    is_same_text(name, TWILIGHT).then_some(TWILIGHT_TITLE)
}
