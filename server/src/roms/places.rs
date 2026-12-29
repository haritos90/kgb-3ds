//! Game folders, as launchers' files on the card place them.

use super::ini::{self, Line};
use crate::card::read_kept;
use crate::homebrew::games::{GameFolder, Holds, Reading, SavesRule};
use crate::homebrew::known;
use crate::paths;
use crate::platform::Fs;

/// Drives the launchers write for the SD card.
const SD_DRIVES: [&str; 2] = ["sd:", "sdmc:"];
/// Most bytes of a launcher's settings file.
const SETTINGS_MAX_BYTES: u64 = 64 * 1024;

/// Where the saves of one folder's games sit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Saves {
    /// In this folder inside the game's, else beside the game.
    Inside(String),
    /// In one folder for every game.
    Folder(String),
    Beside,
}

impl Saves {
    /// Where saves of games in `dir` are looked for.
    pub fn folders(&self, dir: &str) -> Vec<String> {
        match self {
            Saves::Inside(name) => vec![paths::join(dir, name), dir.to_string()],
            Saves::Folder(folder) => vec![folder.clone()],
            Saves::Beside => vec![dir.to_string()],
        }
    }

    /// Where a save of a game in `dir` goes.
    pub fn target(&self, dir: &str) -> String {
        match self {
            Saves::Inside(name) => paths::join(dir, name),
            Saves::Folder(folder) => folder.clone(),
            Saves::Beside => dir.to_string(),
        }
    }

    /// Whether `name`, inside a games folder, holds saves.
    pub fn is_saves_folder(&self, name: &str) -> bool {
        matches!(self, Saves::Inside(inside) if inside.eq_ignore_ascii_case(name))
    }
}

/// A launcher's folder of games, as found on this card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub holds: Holds,
    pub path: String,
    pub saves: Saves,
}

/// The launchers' folders.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Places {
    ds: Place,
    dsiware: Place,
    gba: Place,
}

/// Launcher files, each read once.
struct Files<'a> {
    fs: &'a dyn Fs,
    read: Vec<(&'static str, Option<String>)>,
}

impl Files<'_> {
    fn text(&mut self, path: &'static str) -> Option<&str> {
        if let Some(pos) = self.read.iter().position(|(kept, _)| *kept == path) {
            return self.read[pos].1.as_deref();
        }
        let text =
            read_kept(self.fs, path, SETTINGS_MAX_BYTES).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        self.read.push((path, text));
        self.read.last().and_then(|(_, kept)| kept.as_deref())
    }

    /// What `reading` finds: its ini key, else the whole text.
    fn value(&mut self, reading: &Reading) -> Option<&str> {
        let text = self.text(reading.file)?;
        reading.key.map_or(Some(text), |key| ini_value(text, key))
    }

    /// `folder` as its launcher's file names it.
    fn place(&mut self, folder: &GameFolder) -> Place {
        let named = folder.reading.as_ref().and_then(|reading| self.value(reading)).and_then(card_path);
        let path = named.unwrap_or_else(|| folder.default.to_string());
        Place { holds: folder.holds, path, saves: self.saves(&folder.saves) }
    }

    fn saves(&mut self, rule: &SavesRule) -> Saves {
        let is_on = match &rule.switch {
            Some(switch) => self.value(&switch.reading).is_none_or(|found| found == switch.on),
            None => true,
        };
        match rule.folder {
            _ if !is_on => Saves::Beside,
            folder if folder.starts_with('/') => paths::normalize(folder).map_or(Saves::Beside, Saves::Folder),
            name => Saves::Inside(name.to_string()),
        }
    }
}

/// The value of `key`, `name` in any section or `[section]name`.
pub(crate) fn ini_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let (section, key) = match key.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        Some((section, name)) => (Some(section), name),
        None => (None, key),
    };
    let mut current = "";
    for (line, _) in ini::lines(text) {
        match Line::of(line) {
            Line::Section(name) => current = name.trim(),
            Line::Pair { key: name, value } => {
                let is_section = section.is_none_or(|wanted| wanted.eq_ignore_ascii_case(current));
                if is_section && name.trim().eq_ignore_ascii_case(key) {
                    return Some(value.trim());
                }
            }
            Line::Other => {}
        }
    }
    None
}

/// A launcher's SD path as the card's: `sd:/roms` is `/roms`.
fn card_path(text: &str) -> Option<String> {
    let text = text.trim_matches(|character: char| character == '\0' || character == '"' || character.is_whitespace());
    let (drive, rest) = text.split_at(text.find('/')?);
    let is_sd = drive.is_empty() || SD_DRIVES.iter().any(|known| known.eq_ignore_ascii_case(drive));
    paths::normalize(rest).filter(|_| is_sd)
}

impl Places {
    /// The launchers' folders, as their files name them.
    pub fn read(fs: &dyn Fs) -> Places {
        let mut files = Files { fs, read: Vec::new() };
        Places {
            ds: files.place(&known::DS_GAMES),
            dsiware: files.place(&known::DSIWARE),
            gba: files.place(&known::GBA_GAMES),
        }
    }

    /// DS first: a scan's limit leaves out what comes last.
    pub fn iter(&self) -> impl Iterator<Item = &Place> {
        [&self.ds, &self.dsiware, &self.gba].into_iter()
    }

    /// The folder that holds `holds`.
    pub fn find(&self, holds: Holds) -> &Place {
        match holds {
            Holds::DsGames => &self.ds,
            Holds::DsiWare => &self.dsiware,
            Holds::GbaGames => &self.gba,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::host::HostFs;

    fn card(name: &str, files: &[(&str, &str)]) -> HostFs {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/places-unit").join(name);
        std::fs::remove_dir_all(&root).ok();
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        HostFs::new(&root).unwrap()
    }

    fn placed(places: &Places) -> Vec<(Holds, &str, &Saves)> {
        places.iter().map(|place| (place.holds, place.path.as_str(), &place.saves)).collect()
    }

    fn gba(places: &Places) -> &Place {
        places.find(Holds::GbaGames)
    }

    const TWILIGHT: (&str, &str) =
        ("_nds/TWiLightMenu/settings.ini", "[SRLOADER]\nTHEME = 0\nROM_FOLDER = sd:/roms/nds\n");
    const AGB_OFF: (&str, &str) = ("3ds/open_agb_firm/config.ini", "[general]\nuseSavesFolder=false\n[video]\nx=1\n");

    #[test]
    fn the_launchers_files_give_their_folders() {
        let fs = card("both", &[TWILIGHT, ("3ds/open_agb_firm/lastdir.txt", "sdmc:/gba\0"), AGB_OFF]);
        let inside = Saves::Inside("saves".into());
        let expected = [
            (Holds::DsGames, "/roms/nds", &inside),
            (Holds::DsiWare, "/roms/dsi", &inside),
            (Holds::GbaGames, "/gba", &Saves::Beside),
        ];
        assert_eq!(placed(&Places::read(&fs)), expected);
    }

    #[test]
    fn missing_files_fall_back_to_the_launchers_defaults() {
        let fs = card("missing", &[]);
        let places = Places::read(&fs);
        assert_eq!((places.find(Holds::DsGames).path.as_str(), gba(&places).path.as_str()), ("/roms/nds", "/gba"));
        assert_eq!(gba(&places).saves, Saves::Folder("/3ds/open_agb_firm/saves".into()));
        let fs = card("no-key", &[("_nds/TWiLightMenu/settings.ini", "[SRLOADER]\nTHEME = 1\n")]);
        assert_eq!(Places::read(&fs), places);
    }

    #[test]
    fn other_folders_and_spellings_are_read() {
        let files = [
            ("_nds/TWiLightMenu/settings.ini", "ROM_FOLDER=sd:/Games/DS/"),
            ("3ds/open_agb_firm/lastdir.txt", "sdmc:/\0"),
            ("3ds/open_agb_firm/config.ini", "[general]\nuseSavesFolder = TRUE"),
        ];
        let places = Places::read(&card("moved", &files));
        assert_eq!((places.find(Holds::DsGames).path.as_str(), gba(&places).path.as_str()), ("/Games/DS", "/"));
        // Only the switch's own value counts as on.
        assert_eq!(gba(&places).saves, Saves::Beside);
        // The key counts only in its section.
        let other = card("other-section", &[("3ds/open_agb_firm/config.ini", "[video]\nuseSavesFolder=false")]);
        assert!(matches!(gba(&Places::read(&other)).saves, Saves::Folder(_)));
        // A flashcard's drive is not the SD card.
        let flashcard = card("flashcard", &[("_nds/TWiLightMenu/settings.ini", "ROM_FOLDER = fat:/roms")]);
        assert_eq!(Places::read(&flashcard).find(Holds::DsGames).path, "/roms/nds");
    }

    #[test]
    fn saves_are_looked_for_by_their_rule() {
        let inside = Saves::Inside("saves".into());
        assert_eq!(inside.folders("/roms/nds/RPG"), ["/roms/nds/RPG/saves", "/roms/nds/RPG"]);
        assert_eq!(inside.target("/roms/nds"), "/roms/nds/saves");
        assert!(inside.is_saves_folder("Saves") && !Saves::Beside.is_saves_folder("saves"));
        assert_eq!(Saves::Folder("/s".into()).folders("/gba/x"), ["/s"]);
        assert_eq!(
            (Saves::Beside.folders("/gba"), Saves::Beside.target("/gba")),
            (vec!["/gba".to_string()], "/gba".into())
        );
    }

    #[test]
    fn ini_values_ignore_case_and_spaces() {
        assert_eq!(ini_value("[A]\n rom_folder =  x y \n", "[a]ROM_FOLDER"), Some("x y"));
        assert_eq!(ini_value("[A]\nkey=1\n[B]\nkey=2", "[B]key"), Some("2"));
        assert_eq!(ini_value("[A]\nkey=1\n[B]\nkey=2", "key"), Some("1"));
        assert_eq!(ini_value("no pairs", "key"), None);
        assert_eq!(card_path("relative/path"), None);
        assert_eq!(card_path(" \"sd:/a/b/\" "), Some("/a/b".into()));
    }
}
