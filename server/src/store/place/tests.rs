use super::*;
use crate::storage::{LAST_LINKS_FILE, SETTINGS_FILE, STORES_FILE, Storage};

/// Paths no script reaches, whatever their case.
const NEVER: [&str; 12] = [
    "/Nintendo 3DS",
    "/nintendo 3ds/Private/file",
    "/NINTEN~1/Private/file",
    "%NDS%/Nintendo 3DS/a",
    "/3ds/kgb",
    "/3DS/KGB/settings.ini",
    "%3DSX%/kgb/undo/1/0",
    "/3ds/hub3d/settings.ini",
    "/3ds/3dserver",
    "/3ds",
    "%3DSX%",
    "/3DS",
];
/// Paths that read as no card path at all.
const MALFORMED: [&str; 27] = [
    "",
    "/",
    "//",
    "sample.zip",
    "sample/a.zip",
    "./a",
    "/..",
    "/a/../b",
    "/a/./b",
    "/a//b",
    "//a",
    "/a/",
    "/a\\b",
    "/a:b",
    "/a?b",
    "/a*",
    "/a|b",
    "/a\"b",
    "/a<b>",
    "/a\u{1}b",
    "/a\nb",
    "/a.",
    "/a ",
    "nand:/a",
    "sdmc:a",
    "/:ctrnand/a",
    "%3DSX%a",
];

#[test]
fn a_word_stands_for_its_folder() {
    let of = |text: &str| file(text).unwrap();
    assert_eq!(of("%3DSX%/Sample.3dsx"), "/3ds/Sample.3dsx");
    assert_eq!(of("%NDS%/Sample.nds"), "/Sample.nds");
    assert_eq!(of("%ARCHIVE_DEFAULT%/Sample.zip"), "/Sample.zip");
    assert_eq!(of("%FIRM%/Sample.firm"), "/luma/payloads/Sample.firm");
    assert_eq!(folder("%FIRM%").unwrap(), "/luma/payloads");
}

#[test]
fn any_other_word_is_refused() {
    for text in ["%HOME%/a", "%3dsx%/a", "/a/%3DSX%/b", "%NDS%/%NDS%/a", "/%A_B%", "/a%X%b"] {
        assert_eq!(file(text), Err(refused(text)), "{text}");
        assert_eq!(Output::parse(text), Err(refused(text)), "{text}");
    }
    // A lone sign is part of a name.
    for text in ["/100%.txt", "/50% off/100% free.txt", "/a%%b"] {
        assert_eq!(file(text).as_deref(), Ok(text), "{text}");
    }
}

#[test]
fn a_plain_path_starts_at_the_card() {
    assert_eq!(file("/Sample.cia").as_deref(), Ok("/Sample.cia"));
    assert_eq!(file("sdmc:/Sample.cia").as_deref(), Ok("/Sample.cia"));
    assert_eq!(file("/3ds/Sample App/日本.txt").as_deref(), Ok("/3ds/Sample App/日本.txt"));
    assert_eq!(folder("/3ds/Sample/").as_deref(), Ok("/3ds/Sample"));
}

#[test]
fn a_malformed_path_is_refused() {
    for text in MALFORMED {
        assert_eq!(file(text), Err(refused(text)), "{text:?}");
    }
    for text in ["", "/", "//", "/a//", "a/", "/a/../"] {
        assert_eq!(folder(text), Err(refused(text)), "{text:?}");
        assert_eq!(new_folder(text), Err(refused(text)), "{text:?}");
    }
}

#[test]
fn a_name_that_hides_letters_is_refused() {
    for hidden in ['\u{202e}', '\u{200e}', '\u{2066}', '\u{9b}', '\u{feff}'] {
        let refusal = file(&format!("/a/{hidden}mrif.toob")).unwrap_err();
        assert_eq!((refusal.failure, refusal.detail.as_deref()), (Failure::ScriptPath, Some("/a/mrif.toob")));
        assert!(Output::parse(&format!("/a{hidden}/")).is_err());
        let refusal = Output::parse("/a/").unwrap().at(&format!("b/{hidden}c")).unwrap_err();
        assert_eq!(Fault::of_io(&refusal).detail.as_deref(), Some("c"));
        assert_eq!(Failure::of_io(&refusal), Failure::ArchiveNameRefused);
    }
}

#[test]
fn a_path_has_a_longest_form() {
    let long = |bytes: usize| format!("/{}/{}", "a".repeat(100), "b".repeat(bytes - 102));
    assert!(file(&long(MOST_PATH_BYTES)).is_ok() && file(&long(MOST_PATH_BYTES + 1)).is_err());
    let output = Output::parse(&format!("/{}/", "a".repeat(100))).unwrap();
    assert!(output.at(&"b".repeat(MOST_PATH_BYTES - 102)).is_ok());
    let failed = output.at(&"b".repeat(MOST_PATH_BYTES - 101)).unwrap_err();
    assert_eq!(Failure::of_io(&failed), Failure::PathTooLong);
}

#[test]
fn title_data_and_the_apps_folder_are_never_reached() {
    for text in NEVER {
        assert_eq!(file(text), Err(refused(text)), "{text}");
        assert_eq!(folder(text), Err(refused(text)), "{text}");
    }
    for text in ["/Nintendo 3DS 2/a", "/3ds/kgb2/a", "/3ds/kgb.3dsx", "/roms/Nintendo 3DS/a", "/3ds/a~1.txt"] {
        assert_eq!(file(text).as_deref(), Ok(text), "{text}");
    }
}

#[test]
fn no_step_reaches_a_file_with_a_secret() {
    for path in [SETTINGS_FILE, LAST_LINKS_FILE, STORES_FILE] {
        let (folder, name) = path.rsplit_once('/').unwrap();
        let left =
            [path.to_string(), format!("{path}.kgb-part"), format!("{folder}/.{name}.kgb-old"), path.to_uppercase()];
        for text in left {
            assert_eq!(file(&text), Err(refused(&text)), "{text}");
            assert_eq!(new_folder(&text), Err(refused(&text)), "{text}");
        }
        assert!(Output::parse("/3ds/").unwrap().at(&format!("kgb/{name}")).is_err(), "{name}");
    }
}

#[test]
fn no_other_storage_is_reached() {
    for storage in Storage::ALL.into_iter().filter(|storage| *storage != Storage::Sd) {
        for text in [storage.root().to_string(), format!("{}/a", storage.root()), storage.root().to_uppercase()] {
            assert_eq!(file(&text), Err(refused(&text)), "{text}");
            assert_eq!(Output::parse(&text), Err(refused(&text)), "{text}");
            let failed = Output::parse("/").unwrap().at(&text).unwrap_err();
            assert_eq!(Failure::of_io(&failed), Failure::ArchiveNameRefused, "{text}");
        }
    }
}

#[test]
fn a_folder_that_holds_the_apps_own_may_only_be_made() {
    assert_eq!(new_folder("/3ds").as_deref(), Ok("/3ds"));
    assert_eq!(new_folder("/3ds/Sample/").as_deref(), Ok("/3ds/Sample"));
    for text in ["/3ds/kgb", "/3ds/kgb/a", "/Nintendo 3DS/a", "/3ds/hub3d"] {
        assert_eq!(new_folder(text), Err(refused(text)), "{text}");
    }
}

#[test]
fn start_up_and_system_paths_are_named_but_allowed() {
    let guarded = [
        "/boot.firm",
        "/BOOT.FIRM",
        "/a/BOOT~1.FIR",
        "/a/b.firm",
        "/luma/payloads/a.firm",
        "/luma",
        "/luma/config.ini",
        "/boot.3dsx",
        "/Boot.3DSX",
        "/luma/titles",
        "/luma/titles/a",
        "/luma/titles/0004000000000100x/code.ips",
        "/luma/titles/0004003000008F02/code.ips",
        "/Luma/Titles/0004013000001602",
        "/luma/titles/0004001000021000/romfs/a",
        "/luma/sysmodules/0004013000004202.ips",
        "/LUMA/Config.ini",
        "/luma/plugins/a.firm",
        "/gm9",
        "/gm9/scripts/a.gm9",
        "/private/ds/app",
    ];
    for path in guarded {
        assert!(is_guarded(path), "{path}");
        assert_eq!(file(path).as_deref(), Ok(path), "{path}");
    }
    let open = [
        "/3ds/boot.3dsx",
        "/luma/titles/0004000000000100/code.ips",
        "/luma/titles/0004000000000100",
        "/LUMA/titles/0004000e00055d00/romfs/a",
        "/luma/titles/00048004484E4741/code.ips",
        "/luma/plugins",
        "/luma/plugins/0004000000000100/a.3gx",
        "/luma2/a",
        "/gm9.zip",
        "/3ds/firm",
        "/3ds/luma/a",
    ];
    for path in open {
        assert!(!is_guarded(path), "{path}");
    }
}

#[test]
fn what_luma_loads_into_this_app_is_known() {
    for path in [
        "/luma/titles/000400000F3D5E00",
        "/luma/titles/000400000F3D5E00/code.ips",
        "/Luma/Titles/000400000f3d5e00/exheader.bin",
        "/luma/plugins/000400000F3D5E00/a.3gx",
        // A short name may stand for the folder.
        "/luma/plugins/000400~1/a.3gx",
        "/luma/plugins/DEFAULT.3GX",
    ] {
        assert!(is_loaded_here(path), "{path}");
    }
    for path in [
        "/luma/titles",
        "/luma/plugins",
        "/luma/titles/0004000000000100/code.ips",
        "/luma/plugins/0004000000000100/default.3gx",
        "/luma/plugins/000400000F3D5E000/a.3gx",
        "/3ds/luma/plugins/default.3gx",
    ] {
        assert!(!is_loaded_here(path), "{path}");
    }
}

#[test]
fn what_luma_loads_into_every_title_is_named_alone_and_kept_from_unsigned_stores() {
    for path in [
        "/luma/plugins/default.3gx",
        "/luma/plugins/user_param.bin",
        "/Luma/Plugins/USER_PARAM.BIN",
        "/luma/plugins/USER_P~1.BIN",
    ] {
        assert!(is_named_alone(path) && is_guarded(path) && !is_start_file(path), "{path}");
        let unsigned = Fault { failure: Failure::ScriptUnsigned, detail: Some(path.into()) };
        assert_eq!([true, false].map(|is_signed| refusal(path, is_signed)), [None, Some(unsigned)], "{path}");
    }
    for path in ["/luma/plugins/user_param.txt", "/luma/plugins/0004000000000100/user_param.bin", "/user_param.bin"] {
        assert!(!is_guarded(path), "{path}");
    }
}

#[test]
fn an_unsigned_store_reaches_only_games_folders_below_the_plugins() {
    let unsigned = |path: &str| Some(Fault { failure: Failure::ScriptUnsigned, detail: Some(path.into()) });
    for path in [
        "/luma/plugins/a.3gx",
        "/luma/plugins/.swap",
        "/LUMA/plugins/a.3nx",
        "/luma/plugins/pack/a.3gx",
        "/luma/plugins/000400~2/a.3gx",
        "/luma/plugins/0004001000021000/a.3gx",
        "/luma/plugins/000400000F3D5E00/a.3gx",
        "/cheats/000400000F3D5E00.txt",
        "/Cheats/000400~1.TXT",
        "/luma/customversion_sys.txt",
        "/a.firm",
    ] {
        assert_eq!(refusal(path, false), unsigned(path), "{path}");
        assert_eq!(refusal(path, true), None, "{path}");
    }
    for path in [
        "/luma/plugins",
        "/luma/plugins/0004000000000100",
        "/luma/plugins/0004000000000100/a.3gx",
        "/luma/plugins/0004000000000100/lang/en.txt",
        "/luma/titles/0004000000000100/code.ips",
        "/cheats/0004000000000100.txt",
        "/3ds/cheats/000400000F3D5E00.txt",
    ] {
        assert_eq!(refusal(path, false), None, "{path}");
    }
}

#[test]
fn start_up_programs_and_settings_are_named_by_themselves() {
    for path in ["/boot.firm", "/Boot.3dsx", "/a/b.firm", "/luma/payloads/a.FIRM", "/LUMA/Config.ini"] {
        assert!(is_named_alone(path), "{path}");
    }
    for path in ["/luma", "/luma/payloads", "/luma/titles/0004003000008F02/code.ips", "/3ds/Sample/config.ini"] {
        assert!(!is_named_alone(path), "{path}");
    }
}

#[test]
fn what_the_console_starts_from_is_known() {
    for path in ["/boot.firm", "/Boot.3dsx", "/luma/payloads/a.firm", "/luma/payloads"] {
        assert!(is_start_file(path), "{path}");
    }
    for path in ["/3ds/boot.3dsx", "/luma/config.ini", "/a.firm", "/boot.nds"] {
        assert!(!is_start_file(path), "{path}");
    }
}

#[test]
fn an_output_joins_what_follows_a_match() {
    let at = |start: &str, rest: &str| Output::parse(start).unwrap().at(rest).unwrap();
    assert_eq!(at("/3ds", "/Sample/a.txt"), "/3ds/Sample/a.txt");
    assert_eq!(at("/", "3ds/Sample/a.txt"), "/3ds/Sample/a.txt");
    assert_eq!(at("%NDS%", "/_nds/a"), "/_nds/a");
    assert_eq!(at("/Sample.cia", ""), "/Sample.cia");
    assert_eq!(at("/3ds/Sample/", "/a.txt"), "/3ds/Sample/a.txt");
    assert_eq!(at("/3ds/Sample", "s\\a.txt"), "/3ds/Samples/a.txt");
    assert_eq!(at("/3ds/a-[^/]+", "/b"), "/3ds/a-[^/]+/b");
    assert_eq!((at("/", ""), at("/", "/")), ("/".into(), "/".into()));
    assert_eq!(Output::parse("%3DSX%/").unwrap().start(), "/3ds");
}

#[test]
fn an_output_never_leaves_its_bounds() {
    let failure = |start: &str, rest: &str| Failure::of_io(&Output::parse(start).unwrap().at(rest).unwrap_err());
    for rest in ["/../a", "/a/..", "/a/./b", "/a:b", "/a\u{1}", "/a.", "\\..\\a"] {
        assert_eq!(failure("/3ds/Sample", rest), Failure::ArchiveNameRefused, "{rest:?}");
    }
    assert_eq!(failure("/3ds/Sample", "/../../boot.firm"), Failure::ArchiveNameRefused);
    let closed = [
        ("/", "Nintendo 3DS/a"),
        ("/Nintendo", " 3DS/a"),
        ("/", "NINTEN~1/a"),
        ("/3ds/", "kgb/settings.ini"),
        ("/3ds/k", "gb/undo"),
        ("/3ds", "/hub3d/settings.ini"),
    ];
    for (start, rest) in closed {
        assert_eq!(failure(start, rest), Failure::ScriptPath, "{start}{rest}");
    }
    for text in ["", "a", "/a/../", "/3ds/kgb", "/3ds/kgb/", "/Nintendo 3DS/", "/a//", "/a:", "/.."] {
        assert_eq!(Output::parse(text), Err(refused(text)), "{text:?}");
    }
}
