//! The app's own files: changed on console; settings read there.

use super::{Storage, locate};
use crate::failure::Failure;
use crate::paths::{self, folded};
use crate::{card, card::app_path, card::dirs, card::former};

/// The settings the app reads as it starts.
pub const SETTINGS_FILE: &str = app_path!("/settings.ini");
/// The note a self-update leaves across its restart.
pub const RESUME_FILE: &str = app_path!("/resume");
/// The socket verdict: "ok", "bad" or unanswered starts.
pub const NET_FILE: &str = app_path!("/net-v1");
/// The homebrew table as published, kept by the check.
pub const RELEASES_FILE: &str = app_path!("/homebrew.tsv");
/// The published hash of the table kept.
pub const HASH_FILE: &str = app_path!("/homebrew.sha256");
/// The table key's signature over the hash file.
pub const HASH_SIGNATURE_FILE: &str = app_path!("/homebrew.sha256.sig");
/// The apps the newest tables brought or changed.
pub const NEWS_FILE: &str = app_path!("/homebrew-news.tsv");
/// The games table: a row per title the eShop sold.
pub const GAMES_FILE: &str = app_path!("/games.tsv");
/// The published hash of the games table kept.
pub const GAMES_HASH_FILE: &str = app_path!("/games.sha256");
/// The signature over the games table's hash file.
pub const GAMES_HASH_SIGNATURE_FILE: &str = app_path!("/games.sha256.sig");
/// The orders and places read from the games table.
pub const GAMES_INDEX_FILE: &str = app_path!("/games.index");
/// The titles marked to play later.
pub const PLAY_LATER_FILE: &str = app_path!("/play-later.tsv");

/// What the last scan read of each installed title.
pub const TITLES_FILE: &str = app_path!("/titles-v1");
/// The Done list of Activity, kept from run to run.
pub const DONE_FILE: &str = app_path!("/done-v1");
/// The TWiLight Menu++ autorun value a DS launch replaced.
pub const AUTORUN_FILE: &str = app_path!("/autorun-v1");
/// Codes a DS launch removed, said at the next start.
pub const REMOVED_FILE: &str = app_path!("/removed-v1");
/// There once a DS launch has checked TWiLight Menu++'s codes.
pub const CHECKED_FILE: &str = app_path!("/codes-checked-v1");
/// The games started through a core title, and their play.
pub const PLAYS_FILE: &str = app_path!("/plays-v1");
/// Replace targets whose old set-aside may still wait to go.
pub const ASIDES_FILE: &str = app_path!("/asides-v1");
/// Uploads whose part file may still wait to go.
pub const PARTS_FILE: &str = app_path!("/parts-v1");
/// Song tags and formats read from the music folder.
pub const MUSIC_FILE: &str = app_path!("/music-v1");
/// Recursive directory song and item counts cached on card.
pub const DIRS_FILE: &str = app_path!("/dirs-v1");
/// Saved music playlists and favorites kept across starts.
pub const PLAYLISTS_FILE: &str = app_path!("/playlists-v1");
/// Saved music playback position kept across starts.
pub const MUSIC_RESUME_FILE: &str = app_path!("/music-resume-v1");
/// What the Store's scripts placed, for updates and removal.
pub const STORE_FILE: &str = app_path!("/store-v1");
/// The stores added by link.
pub const STORES_FILE: &str = app_path!("/stores-v1");
/// The links of the last accepted request, one per line.
pub const LAST_LINKS_FILE: &str = app_path!("/last-links");

/// What the app trusts as it starts.
pub const KEPT_FILES: [&str; 30] = [
    SETTINGS_FILE,
    RESUME_FILE,
    NET_FILE,
    RELEASES_FILE,
    HASH_FILE,
    HASH_SIGNATURE_FILE,
    NEWS_FILE,
    GAMES_FILE,
    GAMES_HASH_FILE,
    GAMES_HASH_SIGNATURE_FILE,
    GAMES_INDEX_FILE,
    PLAY_LATER_FILE,
    TITLES_FILE,
    DONE_FILE,
    AUTORUN_FILE,
    REMOVED_FILE,
    CHECKED_FILE,
    PLAYS_FILE,
    ASIDES_FILE,
    PARTS_FILE,
    MUSIC_FILE,
    DIRS_FILE,
    PLAYLISTS_FILE,
    MUSIC_RESUME_FILE,
    STORE_FILE,
    STORES_FILE,
    LAST_LINKS_FILE,
    app_path!("/homebrew.checked"),
    app_path!("/games.checked"),
    app_path!("/", lang::app_id!(), ".checked"),
];

/// Files holding a secret, and why nobody is sent them.
const SECRET_FILES: [(&str, Failure); 3] = [
    (SETTINGS_FILE, Failure::SettingsUnreadable),
    // A link's query may carry a token.
    (LAST_LINKS_FILE, Failure::LinksUnreadable),
    (STORES_FILE, Failure::LinksUnreadable),
];

/// Whether `path` is `file` or a folder above it.
fn leads_to(path: &str, file: &str) -> bool {
    let mut rest = folded(file);
    path == "/"
        || (folded(path).all(|character| rest.next() == Some(character)) && matches!(rest.next(), None | Some('/')))
}

/// Whether `path` may be an app file's short FAT name.
fn is_short_name(path: &str) -> bool {
    paths::is_same(paths::parent(path), dirs::APP) && paths::is_short_name(paths::name(path))
}

/// Whether `path` is what a failed save or reading leaves.
fn is_left(path: &str, file: &str) -> bool {
    card::is_left_by(path, file) || paths::is_same(path, &format!("{file}.bad"))
}

/// Whether `path` is `file` or left of it.
fn is_own(path: &str, file: &str) -> bool {
    paths::is_same(path, file) || is_left(path, file)
}

/// Whether `test` holds for `path`, even inside a former folder.
fn here_or_former(path: &str, test: fn(&str) -> bool) -> bool {
    test(path) || former::in_app_folder(path).is_some_and(|own| test(&own))
}

/// Whether `path` is a folder kept whole, or inside one.
fn in_kept_folder(path: &str) -> bool {
    [dirs::STORES, dirs::UPDATE].iter().any(|folder| paths::is_same(path, folder) || paths::is_inside(folder, path))
}

/// Whether `path` names a kept file.
pub fn is_kept(path: &str) -> bool {
    here_or_former(path, |path| {
        KEPT_FILES.iter().any(|file| is_own(path, file)) || is_short_name(path) || in_kept_folder(path)
    })
}

/// Whether removing or replacing `path` changes a kept file.
pub fn holds_kept(path: &str) -> bool {
    here_or_former(path, |path| {
        let is_held = KEPT_FILES.iter().any(|file| leads_to(path, file) || is_left(path, file));
        is_held || is_short_name(path) || in_kept_folder(path)
    })
}

/// How the undo guards read a path.
enum Read {
    /// On another storage: never the undo space.
    Elsewhere,
    /// The SD card path it resolves to.
    Card(String),
    /// Where it leads is not plain.
    Unclear,
}

/// `path` as the SD card's FAT resolves it.
fn read(path: &str) -> Read {
    if locate(path).is_some_and(|found| found.storage != Storage::Sd) {
        return Read::Elsewhere;
    }
    let mut card = String::with_capacity(path.len() + 1);
    for part in path.split('/').filter(|part| !part.is_empty() && *part != ".") {
        // FAT drops a name's trailing dots and spaces.
        let name = part.trim_end_matches(['.', ' ']);
        // Its length changes nothing about where it leads.
        if name.is_empty() || name.chars().any(paths::is_reserved) {
            return Read::Unclear;
        }
        card.push('/');
        card.push_str(name);
    }
    if card.is_empty() {
        card.push('/');
    }
    Read::Card(card)
}

/// Whether `path` resolves to where `judge` says; unclear ones do.
fn resolves(path: &str, judge: fn(&str) -> bool) -> bool {
    match read(path) {
        Read::Elsewhere => false,
        Read::Card(card) => judge(&card),
        Read::Unclear => true,
    }
}

/// Whether a resolved `path` is the undo space or below.
fn in_undo(path: &str) -> bool {
    paths::is_same(path, dirs::UNDO) || paths::is_inside(dirs::UNDO, path)
}

/// Whether `path` is the undo space or inside it.
pub fn is_undo(path: &str) -> bool {
    resolves(path, |card| here_or_former(card, in_undo))
}

/// Whether removing, moving or copying `path` reaches the undo space.
pub fn holds_undo(path: &str) -> bool {
    resolves(path, |card| here_or_former(card, |own| leads_to(own, dirs::UNDO) || in_undo(own)))
}

/// Whether `path` may hold the PINs.
pub fn is_settings(path: &str) -> bool {
    here_or_former(path, |path| is_own(path, SETTINGS_FILE) || is_short_name(path))
}

/// The refusal of the first secret file that `test` finds.
fn secret_by(path: &str, test: fn(&str, &str) -> bool) -> Option<Failure> {
    let own = former::in_app_folder(path);
    let is_found = |file: &str| test(path, file) || own.as_deref().is_some_and(|own| test(own, file));
    let found = SECRET_FILES.iter().find(|(file, _)| is_found(file)).map(|(_, why)| *why);
    // A short name may stand for any of them.
    found.or_else(|| here_or_former(path, is_short_name).then_some(Failure::SettingsUnreadable))
}

/// Why nobody is sent `path`: it is a secret file.
pub fn secret_at(path: &str) -> Option<Failure> {
    secret_by(path, is_own)
}

/// Why `path` is copied nowhere: it is or holds one.
pub fn secret_within(path: &str) -> Option<Failure> {
    secret_by(path, |path, file| leads_to(path, file) || is_left(path, file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::dirs;
    use crate::paths;

    /// Whether copying `path` would copy the settings file.
    fn holds_settings(path: &str) -> bool {
        secret_within(path) == Some(Failure::SettingsUnreadable)
    }

    #[test]
    fn a_file_with_a_secret_is_kept_and_named_by_one_list() {
        assert!(SECRET_FILES.iter().all(|(file, _)| KEPT_FILES.contains(file)));
        let links = [
            LAST_LINKS_FILE,
            "/3DS/Kgb/LAST-LINKS",
            "/3ds/kgb/last-links.part",
            "/3ds/kgb/.last-links.kgb-old",
            STORES_FILE,
            "/3ds/kgb/stores-v1.part",
            "/3ds/kgb/Stores-v1.BAD",
        ];
        for path in links {
            assert_eq!(secret_at(path), Some(Failure::LinksUnreadable), "{path}");
            assert_eq!(secret_within(path), Some(Failure::LinksUnreadable), "{path}");
            assert!(is_kept(path) && !is_settings(path), "{path}");
        }
        for id in former::IDS {
            let old = paths::join(&former::folder(id), "last-links");
            assert_eq!(secret_at(&old), Some(Failure::LinksUnreadable), "{id}");
        }
        for path in ["/", "/3ds", "/3DS/Kgb"] {
            assert!(secret_at(path).is_none() && secret_within(path).is_some(), "{path}");
        }
        for path in [STORE_FILE, DONE_FILE, dirs::STORES, dirs::LOGS, "/last-links", "/3ds/kgb/last-links.txt"] {
            assert!(secret_at(path).is_none() && secret_within(path).is_none(), "{path}");
        }
    }

    #[test]
    fn kept_files_live_in_the_app_folder() {
        assert!(KEPT_FILES.iter().all(|file| paths::parent(file) == dirs::APP), "{KEPT_FILES:?}");
        assert!(KEPT_FILES.iter().all(|file| paths::normalize(file).as_deref() == Some(*file)));
    }

    #[test]
    fn the_app_folder_is_the_id_in_the_launchers() {
        assert_eq!(dirs::APP, paths::join(dirs::HOMEBREW, crate::ID));
        assert_eq!(paths::parent(dirs::QUEUE), dirs::APP);
    }

    #[test]
    fn kept_downloads_are_work_files_as_the_queue_is() {
        assert_eq!(paths::parent(dirs::DOWNLOADS), dirs::APP);
        for folder in [dirs::QUEUE, dirs::DOWNLOADS] {
            let part = paths::join(folder, "0123456789ABCDEF0123456789ABCDEF.data");
            for path in [folder, part.as_str()] {
                assert!(!holds_kept(path) && !is_undo(path) && !holds_undo(path), "{path}");
            }
        }
    }

    #[test]
    fn names_match_whatever_their_case() {
        for path in [SETTINGS_FILE, "/3DS/KGB/SETTINGS.INI", "/3ds/KgB/Resume", "/3ds/kgb/ſettings.ini"] {
            assert!(is_kept(path) && holds_kept(path), "{path}");
        }
        assert!(is_kept("/3ds/kgb/NET-V1") && is_kept("/3ds/kgb/homebrew.sha256") && is_kept(RELEASES_FILE));
        assert!(is_kept("/3ds/kgb/Plays-V1") && holds_kept(PLAYS_FILE));
        assert!(is_kept("/3ds/kgb/Asides-V1") && holds_kept(ASIDES_FILE));
        assert!(is_kept("/3ds/kgb/Music-V1") && holds_kept(MUSIC_FILE));
        assert!(is_kept("/3ds/kgb/Dirs-V1") && holds_kept(DIRS_FILE));
        assert!(is_kept("/3ds/kgb/Playlists-V1") && holds_kept(PLAYLISTS_FILE));
        assert!(is_kept("/3ds/kgb/Music-Resume-V1") && holds_kept(MUSIC_RESUME_FILE));
        assert!(is_kept("/3ds/kgb/Homebrew.sha256.SIG") && holds_kept(HASH_SIGNATURE_FILE));
        assert!(is_kept("/3ds/kgb/Play-Later.tsv") && holds_kept(PLAY_LATER_FILE));
        assert!(is_kept("/3ds/kgb/GAMES.TSV") && is_kept("/3ds/kgb/Games.Index.part") && holds_kept(GAMES_INDEX_FILE));
        assert!(is_kept("/3ds/kgb/Games.sha256") && is_kept("/3ds/kgb/games.SHA256.sig") && holds_kept(GAMES_FILE));
        for path in ["/3ds/kgb/homebrew.checked", "/3ds/kgb/Games.Checked", "/3ds/kgb/kgb.checked"] {
            assert!(is_kept(path) && holds_kept(path), "{path}");
        }
        for path in ["/3ds/kgb/settings.ini.bak", "/3ds/kgb/settings.in", "/3ds/kgb/net-v2", "/settings.ini"] {
            assert!(!is_kept(path) && !holds_kept(path), "{path}");
        }
    }

    #[test]
    fn what_a_save_leaves_beside_a_kept_file_is_kept() {
        // A name too long to mark leaves its digest's.
        let settings = [
            "/3ds/kgb/settings.ini.part",
            "/3DS/kgb/.Settings.ini.kgb-old",
            "/3ds/kgb/SETTIN~1.PAR",
            "/3DS/KGB/~F247846B0AB6C196467CD7E8E41027C7.PART",
            "/3ds/kgb/.~f247846b0ab6c196467cd7e8e41027c7.kgb-old",
        ];
        for path in settings {
            assert!(is_kept(path) && holds_kept(path) && is_settings(path) && holds_settings(path), "{path}");
        }
        let others = [
            "/3ds/kgb/resume.part",
            "/3ds/kgb/.net-v1.kgb-old",
            "/3ds/kgb/~A83A31320D921B888A48FA5EDD0B4B5A.part",
            "/3ds/kgb/.~82D7DC748D8D2F6C56C9F739298DBE4B.kgb-old",
        ];
        for path in others {
            assert!(is_kept(path) && holds_kept(path) && !is_settings(path), "{path}");
        }
        let unkept = [
            "/3ds/kgb/.settings.ini.kgb-copy",
            "/3ds/kgb/notes.part",
            "/3ds/settings.ini.part",
            "/3ds/kgb/.~F247846B0AB6C196467CD7E8E41027C7.kgb-copy",
            "/3ds/kgb/~AB5AA97074C454A0632057E704220D9A.part",
            "/3ds/~F247846B0AB6C196467CD7E8E41027C7.part",
        ];
        for path in unkept {
            assert!(!is_kept(path) && !holds_kept(path) && !is_settings(path), "{path}");
        }
    }

    #[test]
    fn a_kept_file_that_did_not_read_is_kept_too() {
        for file in KEPT_FILES {
            let bad = format!("{file}.bad");
            assert!(is_kept(&bad) && holds_kept(&bad), "{bad}");
        }
        assert!(is_settings("/3ds/kgb/settings.ini.bad") && holds_settings("/3ds/kgb/settings.ini.bad"));
        assert!(!is_kept("/3ds/kgb/notes.bad") && !holds_kept("/3ds/stores-v1.bad"));
    }

    #[test]
    fn short_names_in_the_app_folder_count_as_kept() {
        for path in ["/3ds/kgb/HOMEBR~1.SHA", "/3DS/Kgb/homebr~2.sha", "/3ds/kgb/HO1A2B~1.SHA"] {
            assert!(is_kept(path) && holds_kept(path), "{path}");
        }
        for path in ["/3ds/kgb/queue/GAME~1.CIA", "/3ds/kgb/notes~x.txt", "/roms/GAME~1.NDS", "/3ds/kgb/~"] {
            assert!(!is_kept(path) && !holds_kept(path), "{path}");
        }
        // Longer than eight and three, no name is short.
        for path in ["/3ds/kgb/readme~final.txt", "/3ds/kgb/notes~2026-12-03.txt", "/3ds/kgb/HOMEBR~1.SHA2"] {
            assert!(!is_kept(path) && !holds_kept(path) && !is_settings(path), "{path}");
        }
    }

    #[test]
    fn only_the_settings_file_and_its_folders_hold_the_pins() {
        for path in [SETTINGS_FILE, "/3DS/KGB/SETTINGS.INI", "/3ds/kgb/ſettings.ini", "/3ds/kgb/settıngs.ini"] {
            assert!(is_settings(path) && holds_settings(path), "{path}");
        }
        for path in ["/", "/3ds", "/3DS/Kgb"] {
            assert!(holds_settings(path) && !is_settings(path), "{path}");
        }
        for path in [RESUME_FILE, NET_FILE, "/3ds/kgb/settings.ini.bak", "/3ds/kgb/logs", "/settings.ini"] {
            assert!(!is_settings(path) && !holds_settings(path), "{path}");
        }
    }

    #[test]
    fn the_undo_space_is_its_folder_and_all_inside_in_any_case() {
        for path in [dirs::UNDO, "/3DS/Kgb/UNDO", "/3ds/kgb/undo/12/0", "/3ds/kgb/undo/index"] {
            assert!(is_undo(path) && !is_kept(path), "{path}");
        }
        for path in ["/3ds/kgb", "/3ds/kgb/undone", "/3ds/kgb/undo.txt", "/undo", "/3ds/undo"] {
            assert!(!is_undo(path), "{path}");
        }
    }

    #[test]
    fn a_former_app_folder_is_guarded_as_the_apps_own() {
        for id in former::IDS {
            let old = former::folder(id);
            let (settings, aside) =
                (paths::join(&old, "Settings.ini"), paths::join(&old, &format!(".settings.ini.{id}-old")));
            assert!(
                is_kept(&settings) && holds_kept(&settings) && is_settings(&settings) && is_settings(&aside),
                "{id}"
            );
            assert!(holds_kept(&old) && holds_settings(&old) && is_undo(&paths::join(&old, "undo/4/0")), "{id}");
            assert!(!holds_kept(&paths::join(&old, "logs")) && !is_kept(&paths::join(&old, "notes.txt")), "{id}");
            // Moved in beside today's settings, its leftover stays secret.
            assert!(is_settings(&paths::join(dirs::APP, &format!(".settings.ini.{id}-old"))), "{id}");
        }
    }

    #[test]
    fn the_undo_space_and_the_folders_above_it_hold_it() {
        for path in ["/", "/3ds", "/3DS/Kgb", dirs::UNDO, "/3ds/kgb/undo/12/0"] {
            assert!(holds_undo(path), "{path}");
        }
        for path in ["/3d", "/3ds/kgb/undone", "/3ds/kgb/queue", "/3ds/undo", "/undo"] {
            assert!(!holds_undo(path), "{path}");
        }
        for id in former::IDS {
            let old = former::folder(id);
            assert!(holds_undo(&old) && holds_undo(&paths::join(&old, "undo/12/0")), "{id}");
            assert!(!holds_undo(&paths::join(&old, "queue")), "{id}");
        }
    }

    #[test]
    fn the_undo_space_is_found_however_the_path_spells_it() {
        let inside =
            ["/3ds/./kgb/undo/4", "//3ds//kgb/undo", "/3ds/kgb/undo/", "/3ds/kgb/undo./4", "/3DS. /Kgb../UnDo"];
        for path in inside {
            assert!(is_undo(path) && holds_undo(path), "{path}");
        }
        for path in ["/3ds/./kgb", "/3ds//", "/3DS/KGB./", "/./", "/3ds /kgb "] {
            assert!(holds_undo(path) && !is_undo(path), "{path}");
        }
        for path in
            ["/3ds/./kgb/undone", "/3ds/kgb/undo.txt", "/3ds/kgb/.undo", "/roms/./undo", "/:ctrnand/3ds/kgb/undo"]
        {
            assert!(!holds_undo(path) && !is_undo(path), "{path}");
        }
    }

    #[test]
    fn a_long_name_elsewhere_is_not_the_undo_space() {
        // 100 letters of three bytes each: FAT stores it.
        let long = format!("/roms/{}.cia", "\u{6f22}".repeat(100));
        assert!(!is_undo(&long) && !holds_undo(&long));
        let inside = format!("/3ds/kgb/undo/{}", "\u{6f22}".repeat(100));
        assert!(is_undo(&inside) && holds_undo(&inside));
    }

    #[test]
    fn a_path_that_does_not_resolve_counts_as_the_undo_space() {
        for path in ["/3ds/kgb/x/../undo", "/roms/..", "/3ds/a:b", "/roms/...", "/:ctrnand/../3ds/kgb/undo"] {
            assert!(is_undo(path) && holds_undo(path), "{path}");
        }
    }

    #[test]
    fn the_added_stores_are_kept_with_their_folder() {
        for path in
            [STORES_FILE, "/3ds/kgb/Stores-V1.part", dirs::STORES, "/3DS/Kgb/STORES", "/3ds/kgb/stores/0a.index"]
        {
            assert!(is_kept(path) && holds_kept(path), "{path}");
        }
        for path in ["/3ds/kgb/stores.txt", "/3ds/kgb/storeroom", "/3ds/stores", "/stores/0a.index"] {
            assert!(!is_kept(path) && !holds_kept(path), "{path}");
        }
        let old = paths::join(&former::folder(former::IDS[0]), "stores/0a.unistore");
        assert!(is_kept(&old) && holds_kept(&old));
    }

    #[test]
    fn a_table_placed_for_import_is_not_kept() {
        let placed = ["/homebrew.tsv", "/homebrew.sha256", "/games.tsv"].map(|name| format!("/3ds/kgb/import{name}"));
        for path in placed.iter().map(String::as_str).chain(["/3ds/kgb/import"]) {
            assert!(!is_kept(path) && !holds_kept(path), "{path}");
        }
    }

    #[test]
    fn folders_above_hold_them_and_their_neighbours_do_not() {
        for path in ["/", "/3ds", "/3DS", "/3ds/kgb", "/3ds/KGB"] {
            assert!(holds_kept(path) && !is_kept(path), "{path}");
        }
        let (shorter, longer) = (&dirs::APP[..dirs::APP.len() - 1], format!("{}x", dirs::APP));
        for path in ["/3d", shorter, &longer, "/3ds/kgb/queue", "/3ds/kgb/logs", "/3ds/kgb/kgb.3dsx"] {
            assert!(!holds_kept(path), "{path}");
        }
    }
}
