use super::names::NOT_ASCII;
use super::*;

/// The DSi side's files, at their places in TWL NAND.
const DSI: [&str; 5] =
    ["sys/HWINFO_S.dat", "sys/HWINFO_N.dat", "shared1/TWLCFG0.dat", "shared1/TWLCFG1.dat", "sys/dev.kp"];

/// Other names a file or its leftovers may take.
const ALIASES: [[&str; 8]; 5] = [
    [
        "hwinfo_s.DAT",
        "HWINFO_S.dat.",
        ".HWINFO_S.dat.kgb-old",
        "HWINFO_S (2).dat",
        "HWINFO~1.HUB",
        "HWINFO_S.HUB",
        "HWINFO_S.PAR",
        ".HWINFO_S.dat.part",
    ],
    [
        "hwinfo_n.DAT",
        "HWINFO_N.dat ",
        ".HWINFO_N.dat.kgb-copy",
        "HWINFO_N.dat.part",
        "HWINFO~1.PAR",
        "HWINFO_N.HUB",
        "HWINFO_N.PAR",
        "HWINFO_N.dat.kgb-rename",
    ],
    [
        "twlcfg0.DAT",
        "TWLCFG0.dat.",
        ".TWLCFG0.dat.kgb-old",
        "TWLCFG0 (2).dat",
        "TWLCFG~1.HUB",
        "TWLCFG0D.HUB",
        "TWLCFG0D.PAR",
        "TWLCFG0(.DAT",
    ],
    [
        "twlcfg1.DAT",
        "TWLCFG1.dat ",
        ".TWLCFG1.dat.part",
        "TWLCFG1.dat.kgb-rename",
        "TWLCFG~2.PAR",
        "TWLCFG1D.HUB",
        "TWLCFG1D.PAR",
        "TWLCFG1(.DAT",
    ],
    ["DEV.KP", "dev.kp.", ".dev.kp.kgb-old", "dev (2).kp", "DEVKP~1.HUB", "DEVKP.HUB", "DEVKP.PAR", "DEV(2).KP"],
];

/// `name` in fullwidth letters, digits and marks.
fn wide(name: &str) -> String {
    let widen = |letter: char| match letter {
        '\u{21}'..='\u{7E}' => char::from_u32(u32::from(letter) + 0xFEE0).unwrap_or(letter),
        _ => letter,
    };
    name.chars().map(widen).collect()
}

#[test]
fn the_dsi_files_are_guarded_as_unique_to_this_console_at_their_places() {
    for file in DSI {
        let path = format!("/:twlnand/{file}");
        assert_eq!(guard(&delete(&[&path])), Some(Protection::ConsoleUnique), "{path}");
        assert!(is_identifying(&path) && holds_identifying(&path), "{path}");
        let folder = paths::parent(&path);
        assert!(holds_identifying(folder) && !is_identifying(folder), "{folder}");
        assert_eq!(guard(&delete(&[folder])), Some(Protection::ConsoleUnique), "{folder}");
    }
    // The DSi system's other files keep its own level.
    for path in ["/:twlnand/sys/TWLFontTable.dat", "/:twlnand/shared1/other.dat", "/:twlnand/shared2/a"] {
        assert_eq!(guard(&delete(&[path])), Some(Protection::TwlSystem), "{path}");
        assert!(!is_identifying(path), "{path}");
    }
}

#[test]
fn the_dsi_files_are_found_in_every_name_a_file_system_may_give_them() {
    for (file, aliases) in DSI.iter().zip(ALIASES) {
        let folder = paths::parent(file);
        for alias in aliases {
            let path = format!("/:twlnand/{folder}/{alias}");
            assert!(is_identifying(&path) && holds_identifying(&path), "{path}");
            assert_eq!(guard(&delete(&[&path])), Some(Protection::ConsoleUnique), "{path}");
            // As the name a Replace lands on.
            let sources = vec![format!("/{alias}")];
            let copy = Change::Copy { sources, target: format!("/:twlnand/{folder}"), on_clash: OnClash::Replace };
            assert_eq!(guard(&copy), Some(Protection::ConsoleUnique), "{path}");
        }
    }
}

#[test]
fn the_dsi_files_are_found_under_look_alike_and_slash_like_spellings() {
    for file in DSI {
        let (folder, name) = file.rsplit_once('/').unwrap();
        let lower = name.to_lowercase();
        let mut asked = vec![
            format!("/:twlnand/{folder}/{}", wide(name)),
            format!("/:twlnand/{folder}\u{FF0F}{name}"),
            format!("/:twlnand/{folder}\u{FF3C}{name}"),
            format!("/:twlnand/{folder}\u{A5}{name}"),
            format!("/:twlnand/{}\u{FF0F}{}", wide(folder), wide(name)),
            format!("/:twlnand/{folder}\\{name}"),
            format!("/:twlnand/{folder}/{name}\u{3000}"),
            format!("/:twlnand/{folder}/{name}\u{FF0E}"),
            format!("/:twlnand/{}/{name}", folder.replace('s', "\u{17F}")),
            format!("/:twlnand/{folder}/{}", lower.replace('i', "\u{131}").replace('k', "\u{212A}")),
            format!("/:twlnand/{folder}/{}", name.replace(['s', 'S'], "\u{17F}")),
            format!("/:twlnand/{folder}/{}", name.to_uppercase()),
            format!("/:twlnand/{folder}/{lower}"),
        ];
        for letter in NOT_ASCII {
            asked.push(format!("/:twlnand/{folder}/{}{letter}{}", &name[..2], &name[2..]));
            asked.push(format!("/:twlnand/{folder}/{name}{letter}"));
        }
        for path in asked {
            assert!(is_identifying(&path) && holds_identifying(&path), "{path}");
            assert_eq!(guard(&delete(&[&path])), Some(Protection::ConsoleUnique), "{path}");
        }
    }
}

#[test]
fn the_dsi_files_are_found_wherever_a_copy_lies_in_either_nand_part() {
    for file in DSI {
        let (folder, name) = file.rsplit_once('/').unwrap();
        let copies = [
            format!("/:twlnand/{folder}-before/{name}"),
            format!("/:twlnand/title/{name}"),
            format!("/:twlnand/{name}"),
            format!("/:ctrnand/data/kept/{name}"),
            format!("/:ctrnand/rw/sys/{name}"),
            format!("/:ctrnand/{name}"),
        ];
        for path in copies {
            assert!(is_identifying(&path), "{path}");
            assert_eq!(guard(&delete(&[&path])), Some(Protection::ConsoleUnique), "{path}");
        }
        // Off NAND, the same names mean nothing.
        for path in [format!("/{file}"), format!("/:gamecard/{file}"), format!("/3ds/{name}")] {
            assert!(!is_identifying(&path) && guard(&delete(&[&path])).is_none(), "{path}");
        }
    }
}

#[test]
fn names_that_only_resemble_a_dsi_file_stay_readable() {
    let others = [
        "sys/HWINFO_X.dat",
        "sys/HWINFO.dat",
        "sys/xHWINFO_S.dat",
        "sys/HWINFO_SS.dat",
        "shared1/TWLCFG2.dat",
        "shared1/TWLCFG.dat",
        "shared1/TWLCFG0",
        "sys/dev.k",
        "sys/dev.kpx",
        "sys/devk.p",
        "sys/devkpx.dat",
        "sys/xdev.kp",
        "sys/TWLFontTable.dat",
    ];
    for file in others {
        assert!(!is_identifying(&format!("/:twlnand/{file}")), "{file}");
    }
}
