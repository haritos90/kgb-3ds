//! Texts that name another row follow that row.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

#[path = "../../tools/tsv.rs"]
#[expect(dead_code, clippy::panic, clippy::print_stdout, reason = "build table helper")]
mod tsv;

#[path = "../table.rs"]
#[expect(dead_code, reason = "the build script writes code with the rest")]
mod table;

use std::collections::BTreeSet;
use std::fs;

const HEADER: &str = "key\tface\tpx\tletters\ten\tru\n";
const NAME: &str = "language_name\tBOLD\t170\t23\tEnglish\tРусский\n";
const RULES: &str = "language_plural\t-\t-\t-\tone_other\tone_few_many\n";
/// The shipped table, read from the crate's folder.
const SHIPPED: &str = "translations.tsv";
/// Rows other texts name: the tabs, the Settings page.
const NAMED: [&str; 2] = ["tab_", "page_"];
/// What a proof renames each row to.
const REPLACED: &str = "Dashboard";

fn crafted(rows: &str) -> table::Table {
    table::parse("crafted", &format!("{HEADER}{NAME}{RULES}{rows}"))
}

/// The faults of `rows` after the language rows.
fn problems(rows: &str) -> Vec<String> {
    crafted(rows).problems()
}

fn texts<'a>(table: &'a table::Table, key: &str) -> Vec<&'a str> {
    let row = table.rows.iter().find(|row| row.key == key).unwrap();
    row.texts.iter().map(String::as_str).collect()
}

#[test]
fn a_name_stands_for_its_rows_text_in_each_language() {
    let table = crafted(concat!(
        "tab_home\tSMALL\t60\t10\tHome\tГлавная\n",
        "tab_files\tSMALL\t60\t10\tFiles\t\n",
        "head_home\tTITLE\t140\t15\t{tab_home}\t{tab_home}\n",
        "see_home\tBODY\t300\t43\tTurn it on in the {tab_home} tab, then {tab_files}.\tВключите во вкладке {tab_home}, затем {tab_files}.\n",
        "see_later\tBODY\t300\t43\tOpen {tab_files}.\t\n",
    ));
    assert!(table.problems().is_empty(), "{:?}", table.problems());
    assert_eq!(texts(&table, "head_home"), ["Home", "Главная"]);
    assert_eq!(
        texts(&table, "see_home"),
        ["Turn it on in the Home tab, then Files.", "Включите во вкладке Главная, затем Files."]
    );
    assert_eq!(texts(&table, "see_later"), ["Open Files.", ""]);
}

#[test]
fn a_name_takes_no_place_among_the_gaps_of_its_row() {
    let table = crafted(concat!(
        "tab_files\tSMALL\t60\t10\tFiles\t\n",
        "show_in\tBODY\t300\t43\tShow {path} in {tab_files}\tПоказать {path} в {tab_files}\n",
        "plain_gap\tBODY\t300\t43\t{} in {tab_files}\t{} в {tab_files}\n",
    ));
    assert!(table.problems().is_empty(), "{:?}", table.problems());
    let row = |key: &str| table.rows.iter().find(|row| row.key == key).unwrap();
    assert_eq!(row("show_in").names(), ["path"]);
    assert_eq!(row("show_in").texts[0], "Show {path} in Files");
    assert_eq!(row("plain_gap").names(), Vec::<&str>::new());
    assert_eq!(row("plain_gap").texts[1], "{} в Files");
}

#[test]
fn a_names_text_is_measured_in_the_row_that_uses_it() {
    struct Even;
    impl table::Drawing for Even {
        fn width(&self, _: &str, text: &str) -> i32 {
            10 * text.chars().count() as i32
        }

        fn has_glyph(&self, _: &str, _: char) -> bool {
            true
        }
    }
    let table = crafted(concat!(
        "tab_home\tSMALL\t100\t15\tHome\tГлавная\n",
        "head_home\tTITLE\t60\t10\t{tab_home}\t{tab_home}\n",
        "see_home\tBODY\t80\t12\tOpen {tab_home}\t\n",
    ));
    // Each row is measured in its own room.
    let wide = [
        "crafted line 5: `head_home` needs 70 px of 60 in `ru`",
        "crafted line 6: `see_home` needs 90 px of 80 in `en`",
    ];
    assert_eq!(table.drawing_problems(&Even), wide);
}

#[test]
fn the_build_refuses_a_name_that_leads_nowhere_useful() {
    let missing = problems("head_home\tTITLE\t140\t15\t{tab_hom}\t\n");
    assert_eq!(missing, ["crafted line 4: `head_home` names `{tab_hom}`, but no row has the key `tab_hom`"]);
    let chain = problems(concat!(
        "tab_home\tSMALL\t60\t10\tHome\t\n",
        "head_home\tTITLE\t140\t15\t{tab_home}\t\n",
        "head_again\tTITLE\t140\t15\t{head_home}\t\n",
    ));
    let turn = "which names `{tab_home}` in turn; a name may stand for plain text only";
    assert_eq!(chain, [format!("crafted line 6: `head_again` names `{{head_home}}`, {turn}")]);
    let loop_ = problems("a_row\tSMALL\t60\t10\t{b_row}\t\nb_row\tSMALL\t60\t10\t{a_row}\t\n");
    assert_eq!(
        loop_,
        [
            "crafted line 4: `a_row` names `{b_row}`, which names `{a_row}` in turn; a name may stand for plain text only",
            "crafted line 5: `b_row` names `{a_row}`, which names `{b_row}` in turn; a name may stand for plain text only",
        ]
    );
    let itself = problems("a_row\tSMALL\t60\t10\tsee {a_row}\t\n");
    assert_eq!(
        itself,
        [
            "crafted line 4: `a_row` names `{a_row}`, which names `{a_row}` in turn; a name may stand for plain text only"
        ]
    );
    let gapped = problems("files_free\tSMALL\t76\t12\t{} free\t\nsee_free\tSMALL\t76\t12\tSee {files_free}\t\n");
    let plain = "whose text has a gap or a form; a name may stand for plain text only";
    assert_eq!(gapped, [format!("crafted line 5: `see_free` names `{{files_free}}`, {plain}")]);
    let counted =
        problems("count_items\tSMALL\t100\t16\t{} item|{} items\t\nsee_items\tSMALL\t100\t16\tSee {count_items}\t\n");
    assert_eq!(counted, [format!("crafted line 5: `see_items` names `{{count_items}}`, {plain}")]);
}

#[test]
fn every_translation_keeps_the_names_of_the_default_text() {
    let rows = "tab_home\tSMALL\t60\t10\tHome\tГлавная\ntab_files\tSMALL\t60\t10\tFiles\tФайлы\n";
    let dropped = problems(&format!("{rows}see_home\tBODY\t300\t43\tOpen {{tab_home}}\tОткройте главную\n"));
    let keep = "keep the default's names";
    assert_eq!(
        dropped,
        [format!("crafted line 6: `see_home` names `{{tab_home}}` in `en` but no name in `ru`; {keep}")]
    );
    let added = problems(&format!("{rows}see_home\tBODY\t300\t43\tOpen Home\tОткройте {{tab_home}}\n"));
    assert_eq!(added, [format!("crafted line 6: `see_home` names no name in `en` but `{{tab_home}}` in `ru`; {keep}")]);
    let other = problems(&format!("{rows}see_home\tBODY\t300\t43\tOpen {{tab_home}}\tОткройте {{tab_files}}\n"));
    assert_eq!(
        other,
        [format!("crafted line 6: `see_home` names `{{tab_home}}` in `en` but `{{tab_files}}` in `ru`; {keep}")]
    );
    // An empty language falls back whole.
    assert!(problems(&format!("{rows}see_home\tBODY\t300\t43\tOpen {{tab_home}}\t\n")).is_empty());
    // Names may stand in another order.
    let both = "Open {tab_home} and {tab_files}\tОткройте {tab_files} и {tab_home}";
    assert!(problems(&format!("{rows}see_both\tBODY\t300\t43\t{both}\n")).is_empty());
}

#[test]
fn a_row_that_is_only_a_name_is_not_a_row_of_only_gaps() {
    let table = crafted("tab_home\tSMALL\t60\t10\tHome\tГлавная\nlog_home\tSMALL\t316\t53\t{tab_home}\t{tab_home}\n");
    assert!(table.problems().is_empty(), "{:?}", table.problems());
    assert_eq!(texts(&table, "log_home"), ["Home", "Главная"]);
    let empty = problems("log_home\tSMALL\t316\t53\t{path}\t\n");
    assert_eq!(empty, ["crafted line 4: `log_home` holds only gaps; its words belong in the row"]);
}

/// Each shipped row as written: key, English text.
fn written() -> Vec<(String, String)> {
    let (_, rows) = tsv::parse(SHIPPED, &fs::read_to_string(SHIPPED).unwrap());
    rows.into_iter().map(|row| (row.cells[0].clone(), row.cells[4].clone())).collect()
}

/// Whether `word` stands in `text` as a whole word.
fn has_word(text: &str, word: &str) -> bool {
    let is_part = |character: char| character.is_alphanumeric() || character == '_';
    text.match_indices(word)
        .any(|(at, _)| !text[..at].ends_with(is_part) && !text[at + word.len()..].starts_with(is_part))
}

/// Rows that spell a name, each with a reason.
const SHARED: &[(&[&str], &str)] = &[
    (&["chip_system", "pill_system", "section_system", "title_type_system"], "the System type of title"),
    (&["setting_group_system"], "the group of settings about the console's system"),
    (&["gauge_system", "debug_system", "diag_system", "diag_system_version"], "the console's system software"),
    (&["fact_system", "release_system"], "the system a game was made for"),
    (&["system_sms"], "a console's name, Master System"),
    (&["genre_music"], "the genre of a game"),
    (&["area_system"], "the System memory area"),
    (&["fact_system_file"], "a file of the console's system"),
    (&["storage_ctr_nand_detail", "titles_nand_unread", "empty_nand_unread"], "the console's system memory"),
    (&["fact_system_time", "fact_system_time_is", "clocks_to_system"], "the console's system clock"),
    (&["toast_keyboard_waits"], "the console's own keyboard"),
    (&["diag_titles"], "the scan that reads the titles"),
    (&["store_standing_unknown"], "the installed titles, which the console lists"),
    (&["title_data_warning"], "the titles themselves, not the tab"),
    (&["kind_files"], "the kind of work done on files"),
    (&["setup_undo_large"], "files in general"),
    (&["store_standing_no_files", "title_files_unread"], "an app's own files"),
    (&["when_done_control_server"], "the settings the server applies"),
    (&["group_store"], "the official shop's record of a title, not the tab"),
    (&["hint_store", "view_store"], "a homebrew store, not the Store tab"),
    (
        &["chip_homebrew", "pill_homebrew", "section_homebrew", "type_homebrew", "title_type_homebrew"],
        "the Homebrew type of title",
    ),
    (&["prompt_launch_homebrew", "error_launcher_missing"], "the Homebrew Launcher app"),
];

#[test]
fn no_text_spells_a_tabs_or_the_settings_pages_name() {
    let rows = written();
    let names: Vec<(&str, &str)> = rows
        .iter()
        .filter(|(key, _)| NAMED.iter().any(|start| key.starts_with(start)))
        .map(|(key, text)| (key.as_str(), text.as_str()))
        .collect();
    assert!(names.len() >= 6, "{names:?}");
    let spelled: BTreeSet<&str> = rows
        .iter()
        .filter(|(key, _)| !names.iter().any(|(name, _)| name == key))
        .filter(|(_, text)| names.iter().any(|(_, word)| has_word(text, word)))
        .map(|(key, _)| key.as_str())
        .collect();
    let allowed: BTreeSet<&str> = SHARED.iter().flat_map(|(keys, _)| keys.iter().copied()).collect();
    let loose: Vec<&&str> = spelled.difference(&allowed).collect();
    assert!(loose.is_empty(), "spell a tab's or page's name by its reference, such as {{tab_home}}: {loose:?}");
    let stale: Vec<&&str> = allowed.difference(&spelled).collect();
    assert!(stale.is_empty(), "no longer spell a name; take them out of SHARED: {stale:?}");
}

#[test]
fn renaming_a_row_changes_every_text_that_names_it() {
    let text = fs::read_to_string(SHIPPED).unwrap();
    let before = table::parse(SHIPPED, &text);
    let named: Vec<&str> = before
        .rows
        .iter()
        .map(|row| row.key.as_str())
        .filter(|key| NAMED.iter().any(|start| key.starts_with(start)))
        .collect();
    for key in named {
        let line = text.lines().find(|line| line.starts_with(&format!("{key}\t"))).unwrap();
        let mut cells: Vec<&str> = line.split('\t').collect();
        cells[4] = REPLACED;
        let renamed = table::parse(SHIPPED, &text.replacen(line, &cells.join("\t"), 1));
        let name = format!("{{{key}}}");
        let (_, written) = tsv::parse(SHIPPED, &text);
        let using: BTreeSet<&str> =
            written.iter().filter(|row| row.cells[4].contains(&name)).map(|row| row.cells[0].as_str()).collect();
        assert!(!using.is_empty(), "no text names `{key}`");
        let changed: BTreeSet<&str> = before
            .rows
            .iter()
            .zip(&renamed.rows)
            .filter(|(old, new)| old.texts != new.texts)
            .map(|(old, _)| old.key.as_str())
            .collect();
        let expected: BTreeSet<&str> = using.iter().copied().chain([key]).collect();
        assert_eq!(changed, expected, "{key}");
        for row in renamed.rows.iter().filter(|row| using.contains(row.key.as_str())) {
            assert!(row.texts[0].contains(REPLACED), "{}: {}", row.key, row.texts[0]);
        }
        let old_word = before.rows.iter().find(|row| row.key == key).unwrap().texts[0].clone();
        let still: Vec<&str> = renamed
            .rows
            .iter()
            .filter(|row| has_word(&row.texts[0], &old_word))
            .map(|row| row.key.as_str())
            .filter(|row| !SHARED.iter().any(|(keys, _)| keys.contains(row)))
            .collect();
        assert_eq!(still, Vec::<&str>::new(), "{key} was `{old_word}`");
    }
}
