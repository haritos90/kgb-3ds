use super::*;

#[test]
fn short_names_made_without_a_number_stand_for_the_file() {
    let untailed = [
        "rw/sys/SECUREIN",
        "rw/sys/securein",
        "rw/sys/LOCALFRI",
        "rw/sys/SECUREIN.HUB",
        "rw/sys/LOCALFRI.PAR",
        "private/MOVABLES.HUB",
        "private/movables.par",
        "private/MOVABLE(.SED",
        "private/MOVABLE(.HUB",
        "dbs/TICKETDB.PAR",
        "dbs/TICKET(2.DB",
        "dbs/ticket(1.db",
        "ro/sys/HWCAL0DA.PAR",
        "ro/sys/HWCAL1DA.HUB",
        "ro/sys/HWCAL0(2.DAT",
        "data/x/SECUREIN.TXT",
        "rw/sys/SECUREIN. ",
    ];
    for name in untailed {
        let path = format!("/:ctrnand/{name}");
        assert!(is_identifying(&path) && holds_identifying(&path), "{path}");
    }
    let others = ["SECUREI", "SECUREINF", "SECUREIN.HUB3", "SECUREIX", "MOVABLE", "TICKET(X.DB", "TICKET(2)X.DB"];
    for name in others {
        assert!(!is_identifying(&format!("/:ctrnand/rw/sys/{name}")), "{name}");
    }
    // A set-aside folder's short name holds the files too.
    assert!(holds_identifying("/:ctrnand/rw/SYS.HUB") && holds_identifying("/:ctrnand/RW(2)"));
    let copy = |name: &str, target: &str| Change::Copy {
        sources: vec![format!("/{name}")],
        target: target.into(),
        on_clash: OnClash::Replace,
    };
    for (name, target) in
        [("SECUREIN", "/:ctrnand/rw/sys"), ("LOCALFRI", "/:ctrnand/rw/sys"), ("SYS.HUB", "/:ctrnand/rw")]
    {
        assert_eq!(guard(&copy(name, target)), Some(Protection::ConsoleUnique), "{name}");
    }
    assert_eq!(guard(&copy("TICKETDB.PAR", "/:ctrnand/dbs")), Some(Protection::TitleDatabase));
}

#[test]
fn slash_like_letters_split_a_path_and_wide_dot_steps_are_refused() {
    let walked = [
        "/:ctrnand/rw/sys\u{FF0F}SecureInfo_A",
        "/:ctrnand/rw\u{FF3C}sys\u{FF3C}SecureInfo_B",
        "/:ctrnand/rw/sys\u{A5}LocalFriendCodeSeed_A",
        "/:ctrnand/private\u{FF0F}movable.sed",
        "/:ctrnand/rw/sys/SecureInfo_A/\u{FF0E}",
    ];
    for path in walked {
        assert!(is_identifying(path) && holds_identifying(path), "{path}");
        assert_eq!(guard(&delete(&[path])), Some(Protection::ConsoleUnique), "{path}");
    }
    for folder in ["/:ctrnand/rw\u{FF0F}sys", "/:ctrnand/rw/\u{FF0E}/sys", "/:ctrnand/rw/ /sys"] {
        assert!(holds_identifying(folder) && !is_identifying(folder), "{folder}");
    }
    let sources = vec!["/sys\u{FF0F}SecureInfo_A".to_string()];
    let copy = Change::Copy { sources, target: "/:ctrnand/rw".into(), on_clash: OnClash::Replace };
    assert_eq!(guard(&copy), Some(Protection::ConsoleUnique));
    // No name tells where a wide `..` leads: refused.
    for path in
        ["/:ctrnand/data/\u{FF0E}\u{FF0E}/rw/sys", "/:twlnand/a/\u{FF0E}\u{FF0E}\u{FF0E}/b", "/:ctrnand/a/. ./b"]
    {
        assert!(is_identifying(path) && holds_identifying(path), "{path}");
        assert_eq!(guard(&delete(&[path])), Some(Protection::ConsoleUnique), "{path}");
    }
    for path in ["/a/\u{FF0E}\u{FF0E}/b", "/:ctrnand/rw/sys\u{2215}SecureInfo_A", "/:ctrnand/a/..b/c"] {
        assert!(!is_identifying(path) && guard(&delete(&[path])).is_none(), "{path}");
    }
}

/// Letters not ASCII: marks, unseen ones, others, from many blocks.
pub(super) const NOT_ASCII: [char; 24] = [
    '\u{AD}',
    '\u{301}',
    '\u{34F}',
    '\u{61C}',
    '\u{115F}',
    '\u{17B4}',
    '\u{180E}',
    '\u{1DC0}',
    '\u{200B}',
    '\u{200E}',
    '\u{202E}',
    '\u{2060}',
    '\u{2066}',
    '\u{206A}',
    '\u{20D0}',
    '\u{3164}',
    '\u{FE0F}',
    '\u{FE20}',
    '\u{FEFF}',
    '\u{FFA0}',
    '\u{1D173}',
    '\u{E0041}',
    '\u{C4}',
    '\u{4E00}',
];

#[test]
fn every_letter_not_ascii_is_dropped_before_the_names_compare() {
    for letter in NOT_ASCII {
        for path in [format!("/:ctrnand/rw/sys/Secure{letter}Info_A"), format!("/:ctrnand/dbs/ticket.db{letter}")] {
            assert!(is_identifying(&path), "U+{:04X} {path}", u32::from(letter));
            assert!(guard(&delete(&[&path])).is_some(), "U+{:04X}", u32::from(letter));
        }
    }
    // A letter in place of another is not the name.
    for name in
        ["SecureInfo_\u{C4}", "S\u{E9}cureInfo_A", "Secure Info_A", "Secure\u{3000}Info_A", "SecureInfo_A\u{3000}x"]
    {
        assert!(!is_identifying(&format!("/:ctrnand/rw/sys/{name}")), "{name}");
    }
}

#[test]
fn cut_copies_of_identifying_files_stay_guarded() {
    let copied = |start: &str, numbers: &str, extension: &str| format!("/:ctrnand/x/{start}{numbers}{extension}");
    // With an extension, and padded with dropped letters.
    let ascii = copied("movable", &format!(" (10){}", " (2)".repeat(59)), ".sed");
    let padded = copied("SecureInfo_A", &format!("{} (10){}", "\u{436}".repeat(11), " (2)".repeat(56)), "");
    // Dropping a two-unit letter leaves 254 units.
    let astral = copied("movable", &format!("{} (2\u{1f600})", " (2)".repeat(59)), ".sed");
    let plain_astral = copied("SecureInfo_A", &format!("{} (1000\u{1f600})", " (2)".repeat(58)), "");
    for (path, expected_units) in [(ascii, 255), (padded, 255), (astral, 254), (plain_astral, 254)] {
        assert!(is_identifying(&path), "{path}");
        let cut = paths::join(paths::parent(&path), &paths::numbered(paths::name(&path), false, 3));
        assert!(paths::is_valid_name(paths::name(&cut)), "{cut}");
        assert_eq!(paths::units(paths::name(&cut)), expected_units, "{cut}");
        assert!(is_identifying(&cut) && holds_identifying(&cut), "{cut}");
    }
}
