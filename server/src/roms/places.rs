//! Game folders: the table names them, launchers' files place them.

use std::collections::HashMap;

use super::ini::{self, Line};
use crate::card::read_capped;
use crate::homebrew::Releases;
use crate::homebrew::games::{Games, Holds, Reading, SavesRule};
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

/// The launchers' folders; none without a table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places(Vec<Place>);

/// Launcher files, each read once.
struct Files<'a> {
    fs: &'a dyn Fs,
    read: HashMap<String, Option<String>>,
}

impl Files<'_> {
    fn text(&mut self, path: &str) -> Option<&str> {
        let fs = self.fs;
        let read =
            || read_capped(fs, path, SETTINGS_MAX_BYTES).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
        self.read.entry(path.to_string()).or_insert_with(read).as_deref()
    }

    /// What `reading` finds: its ini key, else the whole text.
    fn value(&mut self, reading: &Reading) -> Option<&str> {
        let text = self.text(&reading.file)?;
        if reading.key.is_empty() { Some(text) } else { ini_value(text, &reading.key) }
    }

    fn saves(&mut self, rule: &SavesRule) -> Saves {
        let is_on = match &rule.switch {
            Some(switch) => self.value(&switch.reading).is_none_or(|found| found == switch.on),
            None => true,
        };
        match rule.folder.as_str() {
            "" => Saves::Beside,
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
    /// The kept table's launchers, placed by their files.
    pub fn read(fs: &dyn Fs) -> Places {
        Places::resolve(fs, &Releases::launchers(&Releases::read_kept(fs)))
    }

    /// `launchers`' folders, as their files on the card name them.
    pub fn resolve<'a>(fs: &dyn Fs, launchers: impl IntoIterator<Item = &'a Games>) -> Places {
        let mut files = Files { fs, read: HashMap::new() };
        let mut found = Vec::new();
        for games in launchers {
            let saves = files.saves(&games.saves);
            for folder in &games.folders {
                let named = folder.reading.as_ref().and_then(|reading| files.value(reading)).and_then(card_path);
                let path = named.or_else(|| paths::normalize(&folder.default));
                found.extend(path.map(|path| Place { holds: folder.holds, path, saves: saves.clone() }));
            }
        }
        Places(found)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Place> {
        self.0.iter()
    }

    /// The first folder that holds `holds`.
    pub fn find(&self, holds: Holds) -> Option<&Place> {
        self.0.iter().find(|place| place.holds == holds)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::host::HostFs;

    /// The kept table with the rows `sources.tsv` fills.
    pub(crate) fn table() -> String {
        let sources = include_str!("../../../tools/homebrew/sources.tsv");
        let row = |line: &str| line.split_once('\t').map(|(name, rest)| format!("{name}{}{rest}\n", "\t".repeat(7)));
        format!(
            "checked\t1\n{}\n{}",
            crate::homebrew::HEADER,
            sources.lines().skip(1).filter_map(row).collect::<String>()
        )
    }

    fn launchers() -> Vec<Games> {
        Releases::launchers(&table())
    }

    /// The table's folders, as `fs`'s launcher files place them.
    pub(crate) fn sample(fs: &dyn Fs) -> Places {
        Places::resolve(fs, &launchers())
    }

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
        places.find(Holds::GbaGames).unwrap()
    }

    const TWILIGHT: (&str, &str) =
        ("_nds/TWiLightMenu/settings.ini", "[SRLOADER]\nTHEME = 0\nROM_FOLDER = sd:/roms/nds\n");
    const AGB_OFF: (&str, &str) = ("3ds/open_agb_firm/config.ini", "[general]\nuseSavesFolder=false\n[video]\nx=1\n");

    #[test]
    fn the_launchers_files_give_their_folders() {
        let fs = card("both", &[TWILIGHT, ("3ds/open_agb_firm/lastdir.txt", "sdmc:/gba\0"), AGB_OFF]);
        let inside = Saves::Inside("saves".into());
        let expected = [
            (Holds::GbaGames, "/gba", &Saves::Beside),
            (Holds::DsGames, "/roms/nds", &inside),
            (Holds::DsiWare, "/roms/dsi", &inside),
        ];
        assert_eq!(placed(&Places::resolve(&fs, &launchers())), expected);
    }

    #[test]
    fn missing_files_fall_back_to_the_tables_defaults() {
        let fs = card("missing", &[]);
        let places = Places::resolve(&fs, &launchers());
        assert_eq!(
            (places.find(Holds::DsGames).unwrap().path.as_str(), gba(&places).path.as_str()),
            ("/roms/nds", "/gba")
        );
        assert_eq!(gba(&places).saves, Saves::Folder("/3ds/open_agb_firm/saves".into()));
        let fs = card("no-key", &[("_nds/TWiLightMenu/settings.ini", "[SRLOADER]\nTHEME = 1\n")]);
        assert_eq!(Places::resolve(&fs, &launchers()), places);
    }

    #[test]
    fn without_a_table_no_folder_is_known() {
        let fs = card("no-table", &[TWILIGHT]);
        assert_eq!(Places::read(&fs), Places::default());
        let fs = card("kept-table", &[TWILIGHT, ("3ds/kgb/homebrew.tsv", &table())]);
        assert_eq!(Places::read(&fs), Places::resolve(&fs, &launchers()));
    }

    #[test]
    fn other_folders_and_spellings_are_read() {
        let files = [
            ("_nds/TWiLightMenu/settings.ini", "ROM_FOLDER=sd:/Games/DS/"),
            ("3ds/open_agb_firm/lastdir.txt", "sdmc:/\0"),
            ("3ds/open_agb_firm/config.ini", "[general]\nuseSavesFolder = TRUE"),
        ];
        let places = Places::resolve(&card("moved", &files), &launchers());
        assert_eq!(
            (places.find(Holds::DsGames).unwrap().path.as_str(), gba(&places).path.as_str()),
            ("/Games/DS", "/")
        );
        // Only the switch's own value counts as on.
        assert_eq!(gba(&places).saves, Saves::Beside);
        // The key counts only in its section.
        let other = card("other-section", &[("3ds/open_agb_firm/config.ini", "[video]\nuseSavesFolder=false")]);
        assert!(matches!(gba(&Places::resolve(&other, &launchers())).saves, Saves::Folder(_)));
        // A flashcard's drive is not the SD card.
        let flashcard = card("flashcard", &[("_nds/TWiLightMenu/settings.ini", "ROM_FOLDER = fat:/roms")]);
        assert_eq!(Places::resolve(&flashcard, &launchers()).find(Holds::DsGames).unwrap().path, "/roms/nds");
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
