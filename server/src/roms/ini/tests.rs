use super::*;

/// The keys a DS launch writes, the game's path first.
fn launch_keys(path: &str) -> Vec<(&str, &str)> {
    vec![
        ("ROM_PATH", path),
        ("LAUNCH_TYPE", "1"),
        ("PREVIOUS_USED_DEVICE", "0"),
        ("SLOT1_LAUNCHED", "0"),
        ("HOMEBREW_BOOTSTRAP", "0"),
        ("AUTORUNGAME", "1"),
    ]
}

const GAME: &str = "sd:/roms/nds/Dash Kart.nds";

/// A settings file TWiLight Menu++ wrote, then a person edited.
fn written(ending: &str) -> String {
    [
        "; edited by hand",
        "[SRLOADER]",
        "ROM_FOLDER = sd:/roms/nds",
        "ROM_PATH = sd:/roms/nds/Old Game.nds",
        "THEME = 1",
        "LAUNCH_TYPE = 3",
        "BOOTSTRAP_FILE = 0",
        "",
        "[CUSTOM]",
        "ROM_PATH = keep me",
        "",
    ]
    .join(ending)
}

/// Checks that only `keys`' lines differ, and in which way.
fn only_keys_changed(before: &str, after: &str, keys: &[(&str, &str)]) {
    let (before, after): (Vec<_>, Vec<_>) = (lines(before).collect(), lines(after).collect());
    let set = |line: &str| keys.iter().any(|(key, value)| line == format!("{key} = {value}"));
    let (mut at, mut changed) = (0, 0);
    for (line, ending) in &after {
        let old = before.get(at).copied();
        if old == Some((line, ending)) {
            at += 1;
        } else if old.is_some_and(|(old, _)| *line == old && at + 1 == before.len()) {
            // The last line gained the break the added keys need.
            at += 1;
        } else {
            assert!(set(line), "{line:?} changed");
            let is_last = at + 1 == before.len();
            let is_rewritten = old.is_some_and(|(old, old_ending)| {
                let is_key = keys.iter().any(|(key, _)| Line::of(old).is_key(key) && line.starts_with(key));
                is_key && (old_ending == *ending || is_last)
            });
            at += usize::from(is_rewritten);
            changed += 1;
        }
    }
    assert_eq!((at, changed), (before.len(), keys.len()));
}

#[test]
fn keys_are_rewritten_in_place_and_missing_ones_end_the_section() {
    let before = written("\r\n");
    let after = with_keys(&before, "SRLOADER", &launch_keys(GAME)).unwrap();
    let expected = [
        "; edited by hand",
        "[SRLOADER]",
        "ROM_FOLDER = sd:/roms/nds",
        "ROM_PATH = sd:/roms/nds/Dash Kart.nds",
        "THEME = 1",
        "LAUNCH_TYPE = 1",
        "BOOTSTRAP_FILE = 0",
        "PREVIOUS_USED_DEVICE = 0",
        "SLOT1_LAUNCHED = 0",
        "HOMEBREW_BOOTSTRAP = 0",
        "AUTORUNGAME = 1",
        "",
        "[CUSTOM]",
        "ROM_PATH = keep me",
        "",
    ]
    .join("\r\n");
    assert_eq!(after, expected);
    only_keys_changed(&before, &after, &launch_keys(GAME));
    assert_eq!(value(&after, "SRLOADER", "ROM_PATH"), Some(GAME));
    assert_eq!(value(&after, "CUSTOM", "ROM_PATH"), Some("keep me"));
}

#[test]
fn each_file_keeps_its_own_line_breaks() {
    let before = written("\n");
    let after = with_keys(&before, "SRLOADER", &launch_keys(GAME)).unwrap();
    assert!(!after.contains('\r'));
    assert_eq!(after, with_keys(&written("\r\n"), "SRLOADER", &launch_keys(GAME)).unwrap().replace("\r\n", "\n"));
    only_keys_changed(&before, &after, &launch_keys(GAME));
    // Without any break, the file takes TWiLight Menu++'s own.
    assert_eq!(with_keys("[SRLOADER]", "SRLOADER", &[("A", "1")]).unwrap(), "[SRLOADER]\r\nA = 1");
}

#[test]
fn a_file_without_a_last_line_break_stays_without_one() {
    let before = "[SRLOADER]\r\nTHEME = 1";
    let after = with_keys(before, "SRLOADER", &[("THEME", "2"), ("AUTORUNGAME", "1")]).unwrap();
    assert_eq!(after, "[SRLOADER]\r\nTHEME = 2\r\nAUTORUNGAME = 1");
    let rewritten = with_keys(before, "SRLOADER", &[("THEME", "0")]).unwrap();
    assert_eq!(rewritten, "[SRLOADER]\r\nTHEME = 0");
    only_keys_changed(before, &after, &[("THEME", "2"), ("AUTORUNGAME", "1")]);
}

#[test]
fn the_first_of_two_keys_is_the_one_rewritten() {
    let before = "[SRLOADER]\nAUTORUNGAME = 0\nAUTORUNGAME = 0\n";
    let after = with_keys(before, "SRLOADER", &[("AUTORUNGAME", "1")]).unwrap();
    assert_eq!(after, "[SRLOADER]\nAUTORUNGAME = 1\nAUTORUNGAME = 0\n");
    assert_eq!(value(&after, "SRLOADER", "AUTORUNGAME"), Some("1"));
    // Only a name's first section is read and written.
    let twice = "[SRLOADER]\nA = 1\n[SRLOADER]\nB = 2\n";
    assert_eq!(with_keys(twice, "SRLOADER", &[("B", "3")]).unwrap(), "[SRLOADER]\nA = 1\nB = 3\n[SRLOADER]\nB = 2\n");
    assert_eq!(value(twice, "SRLOADER", "B"), None);
}

#[test]
fn a_whole_line_is_the_value_so_its_tail_goes_too() {
    let before = "[SRLOADER]\n  ROM_PATH=sd:/a.nds ; old game  \n";
    let after = with_keys(before, "SRLOADER", &[("ROM_PATH", GAME)]).unwrap();
    assert_eq!(after, format!("[SRLOADER]\nROM_PATH = {GAME}\n"));
    assert_eq!(value(before, "SRLOADER", "ROM_PATH"), Some("sd:/a.nds ; old game"));
    // Comments, lines without `=`, and other spellings are not keys.
    let comments = "[SRLOADER]\n;ROM_PATH = a\n//ROM_PATH = b\n!ROM_PATH = c\nrom_path = d\nROM_PATH\n";
    let after = with_keys(comments, "SRLOADER", &[("ROM_PATH", "e")]).unwrap();
    assert_eq!(after, format!("{comments}ROM_PATH = e\n"));
}

#[test]
fn missing_keys_follow_the_sections_last_line_not_its_blanks() {
    let before = "\u{feff}[OTHER]\nA = 1\n\n[SRLOADER] ; menu\nTHEME = 1\n; last word\n\n\n[NEXT]\nB = 2";
    let after = with_keys(before, "SRLOADER", &[("SLOT1_LAUNCHED", "0")]).unwrap();
    let expected =
        "\u{feff}[OTHER]\nA = 1\n\n[SRLOADER] ; menu\nTHEME = 1\n; last word\nSLOT1_LAUNCHED = 0\n\n\n[NEXT]\nB = 2";
    assert_eq!(after, expected);
    let empty = with_keys("[SRLOADER]\n\n[NEXT]\n", "SRLOADER", &[("A", "1")]).unwrap();
    assert_eq!(empty, "[SRLOADER]\nA = 1\n\n[NEXT]\n");
    assert_eq!(value("\u{feff}[SRLOADER]\nA = 1", "SRLOADER", "A"), Some("1"));
}

#[test]
fn empty_values_and_long_paths_are_written_whole() {
    let before = "[SRLOADER]\r\nROM_PATH =\r\nHOMEBREW_BOOTSTRAP = \r\n";
    assert_eq!(value(before, "SRLOADER", "ROM_PATH"), Some(""));
    let long = format!("sd:/{}.nds", "Folder/".repeat(42));
    assert_eq!(long.len(), 302);
    let after = with_keys(before, "SRLOADER", &[("ROM_PATH", &long), ("HOMEBREW_BOOTSTRAP", "")]).unwrap();
    assert_eq!(after, format!("[SRLOADER]\r\nROM_PATH = {long}\r\nHOMEBREW_BOOTSTRAP = \r\n"));
    assert_eq!(value(&after, "SRLOADER", "ROM_PATH"), Some(long.as_str()));
}

#[test]
fn a_missing_section_follows_the_last_line_after_a_blank_one() {
    assert_eq!(with_keys("", "SRLOADER", &[("A", "1"), ("B", "")]).unwrap(), "[SRLOADER]\r\nA = 1\r\nB = \r\n");
    let other = with_keys("[OTHER]\nA = 0\n", "SRLOADER", &[("A", "1")]).unwrap();
    assert_eq!(other, "[OTHER]\nA = 0\n\n[SRLOADER]\nA = 1\n");
    assert_eq!(value(&other, "OTHER", "A"), Some("0"));
    let unbroken = with_keys("THEME = 1", "SRLOADER", &[("A", "1")]).unwrap();
    assert_eq!(unbroken, "THEME = 1\r\n\r\n[SRLOADER]\r\nA = 1\r\n");
    let blank_end = with_keys("[OTHER]\r\n\r\n", "SRLOADER", &[("A", "1")]).unwrap();
    assert_eq!(blank_end, "[OTHER]\r\n\r\n[SRLOADER]\r\nA = 1\r\n");
    // Another spelling is another section.
    let lower = with_keys("[srloader]\nA = 0\n", "SRLOADER", &[("A", "1")]).unwrap();
    assert_eq!(lower, "[srloader]\nA = 0\n\n[SRLOADER]\nA = 1\n");
    assert!(has_section(&lower, "SRLOADER") && !has_section("[srloader]\n", "SRLOADER"));
}

#[test]
fn nothing_is_made_with_a_break_in_a_value() {
    assert_eq!(with_keys("[SRLOADER]\n", "SRLOADER", &[("A", "sd:/a\nb.nds")]), None);
    assert_eq!(with_keys("", "SRLOADER", &[("A", "sd:/a\rb.nds")]), None);
}

#[test]
fn lines_keep_every_kind_of_break() {
    let split: Vec<(&str, &str)> = lines("a\r\nb\nc\rd").collect();
    assert_eq!(split, [("a", "\r\n"), ("b", "\n"), ("c", "\r"), ("d", "")]);
    assert_eq!(lines("\n\n").collect::<Vec<_>>(), [("", "\n"), ("", "\n")]);
    assert_eq!(Line::of(" [SRLOADER] x"), Line::Section("SRLOADER"));
    assert_eq!(Line::of("\tKEY \t=\t v "), Line::Pair { key: "KEY", value: "v" });
}
