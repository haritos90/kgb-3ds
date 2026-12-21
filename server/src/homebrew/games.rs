//! Where a launcher keeps games and saves, per the table.

use std::fmt::{self, Write};

use super::{SEPARATOR, clean, split};

/// Splits a folder's or rule's parts; FAT forbids it.
const PART: char = ':';
const DS_GAMES: &str = "ds";
const DSIWARE: &str = "dsi";
const GBA_GAMES: &str = "gba";
/// Parts of a folder, and of a switched saves rule.
const FOLDER_PARTS: usize = 4;
const SAVES_PARTS: usize = 4;

/// What a launcher's folder holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Holds {
    DsGames,
    /// Software only a DSi runs.
    DsiWare,
    GbaGames,
}

impl Holds {
    fn parse(text: &str) -> Option<Holds> {
        match text {
            DS_GAMES => Some(Holds::DsGames),
            DSIWARE => Some(Holds::DsiWare),
            GBA_GAMES => Some(Holds::GbaGames),
            _ => None,
        }
    }

    fn text(self) -> &'static str {
        match self {
            Holds::DsGames => DS_GAMES,
            Holds::DsiWare => DSIWARE,
            Holds::GbaGames => GBA_GAMES,
        }
    }
}

/// A value in a launcher's file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub file: String,
    /// `name` or `[section]name`; empty takes the whole text.
    pub key: String,
}

/// A folder of games, written `kind:default[:file[:key]]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameFolder {
    pub holds: Holds,
    pub default: String,
    pub reading: Option<Reading>,
}

/// Turns a saves folder on while its value is `on`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    pub reading: Reading,
    /// A missing value counts as on.
    pub on: String,
}

/// Saves, written `folder[:file:key:on]`: in `folder` while on, else beside.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavesRule {
    /// Relative: inside each game's folder. Empty: beside each game.
    pub folder: String,
    pub switch: Option<Switch>,
}

/// A launcher's game folders and its saves rule.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Games {
    pub folders: Vec<GameFolder>,
    pub saves: SavesRule,
}

impl Games {
    /// From the table's two columns; unreadable folders are skipped.
    pub(super) fn parse(folders: &str, saves: &str) -> Games {
        Games { folders: split(folders).filter_map(GameFolder::parse).collect(), saves: SavesRule::parse(saves) }
    }

    /// The folders column.
    pub(super) fn folders_field(&self) -> impl fmt::Display + '_ {
        fmt::from_fn(|formatter| {
            self.folders.iter().enumerate().try_for_each(|(i, folder)| {
                if i > 0 {
                    formatter.write_char(SEPARATOR)?;
                }
                write!(formatter, "{folder}")
            })
        })
    }
}

/// `parts` cleaned and joined by `PART`.
fn joined<'a>(parts: impl Iterator<Item = &'a str> + Clone + 'a) -> impl fmt::Display + 'a {
    fmt::from_fn(move |formatter| {
        parts.clone().enumerate().try_for_each(|(i, part)| {
            if i > 0 {
                formatter.write_char(PART)?;
            }
            write!(formatter, "{}", clean(part))
        })
    })
}

impl GameFolder {
    fn parse(text: &str) -> Option<GameFolder> {
        let mut parts = text.splitn(FOLDER_PARTS, PART);
        let (holds, default) = (Holds::parse(parts.next()?)?, parts.next()?.to_string());
        let file = parts.next().filter(|file| !file.is_empty());
        let key = parts.next().unwrap_or_default();
        let reading = file.map(|file| Reading { file: file.into(), key: key.into() });
        Some(GameFolder { holds, default, reading })
    }
}

impl fmt::Display for GameFolder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let file = self.reading.iter().map(|reading| reading.file.as_str());
        let key = self.reading.iter().map(|reading| reading.key.as_str()).filter(|key| !key.is_empty());
        write!(f, "{}", joined([self.holds.text(), self.default.as_str()].into_iter().chain(file).chain(key)))
    }
}

impl SavesRule {
    fn parse(text: &str) -> SavesRule {
        let mut parts = text.splitn(SAVES_PARTS, PART);
        let folder = parts.next().unwrap_or_default().to_string();
        let switch = match [(); 3].map(|()| parts.next()) {
            [Some(file), Some(key), Some(on)] if !file.is_empty() => {
                Some(Switch { reading: Reading { file: file.into(), key: key.into() }, on: on.into() })
            }
            _ => None,
        };
        SavesRule { folder, switch }
    }
}

impl fmt::Display for SavesRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let switch = self
            .switch
            .iter()
            .flat_map(|entry| [entry.reading.file.as_str(), entry.reading.key.as_str(), entry.on.as_str()]);
        write!(f, "{}", joined([self.folder.as_str()].into_iter().chain(switch)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWILIGHT: &str = "ds:/roms/nds:/_nds/TWiLightMenu/settings.ini:ROM_FOLDER|dsi:/roms/dsi";
    const AGB_FOLDER: &str = "gba:/gba:/3ds/open_agb_firm/lastdir.txt";
    const AGB_SAVES: &str = "/3ds/open_agb_firm/saves:/3ds/open_agb_firm/config.ini:[general]useSavesFolder:true";

    #[test]
    fn folders_and_saves_read_back_as_written() {
        let twilight = Games::parse(TWILIGHT, "saves");
        assert_eq!(twilight.folders.len(), 2);
        let reading = twilight.folders[0].reading.as_ref().unwrap();
        assert_eq!((reading.file.as_str(), reading.key.as_str()), ("/_nds/TWiLightMenu/settings.ini", "ROM_FOLDER"));
        assert_eq!((twilight.folders[1].holds, twilight.folders[1].reading.is_none()), (Holds::DsiWare, true));
        assert_eq!(
            (twilight.folders_field().to_string(), twilight.saves.to_string()),
            (TWILIGHT.into(), "saves".into())
        );
        let agb = Games::parse(AGB_FOLDER, AGB_SAVES);
        let switch = agb.saves.switch.as_ref().unwrap();
        assert_eq!((switch.reading.key.as_str(), switch.on.as_str()), ("[general]useSavesFolder", "true"));
        assert_eq!(agb.folders[0].reading.as_ref().unwrap().key, "");
        assert_eq!((agb.folders_field().to_string(), agb.saves.to_string()), (AGB_FOLDER.into(), AGB_SAVES.into()));
        assert_eq!(Games::parse("", ""), Games::default());
    }

    #[test]
    fn unknown_kinds_and_broken_rules_are_left_out() {
        let games = Games::parse("psp:/psp|ds|gba:/gba", "/saves:/config.ini:key");
        assert_eq!(games.folders.iter().map(|folder| folder.holds).collect::<Vec<_>>(), [Holds::GbaGames]);
        assert_eq!((games.saves.folder.as_str(), games.saves.switch), ("/saves", None));
    }
}
