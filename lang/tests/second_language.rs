//! A second column becomes a language the code can read.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

#[path = "../../tools/tsv.rs"]
#[expect(dead_code, clippy::panic, clippy::print_stdout, reason = "build table helper")]
mod tsv;

#[path = "../table.rs"]
#[expect(dead_code, reason = "the build script writes code with the rest")]
mod table;

#[path = "../pseudo.rs"]
mod pseudo;

use lang::{FaceName, Plural};

/// The code the build wrote from `second_language.tsv`.
mod generated {
    use super::{FaceName, Plural};
    include!(concat!(env!("OUT_DIR"), "/proof.rs"));
}

#[path = "../src/texts.rs"]
mod texts;

#[path = "../src/numbers.rs"]
mod numbers;

use generated::{Label, Language};
use numbers::{Locale, NumberFormat};

/// The language of the table's second column.
const SECOND: Language = Language::ALL[1];
const HEADER: &str = "key\tface\tpx\tletters\ten\tru\n";
const NAME: &str = "language_name\tBOLD\t170\t23\tEnglish\tРусский\n";
const RULES: &str = "language_plural\t-\t-\t-\tone_other\tone_few_many\n";

#[test]
fn each_column_is_a_language() {
    assert_eq!(Language::ALL.len(), 2);
    assert_eq!(Language::ALL.map(Language::code), ["en", "ru"]);
    assert_eq!(Language::ALL.map(Language::name), ["English", "Русский"]);
    assert_eq!(Language::default(), Language::DEFAULT);
}

#[test]
fn texts_come_from_their_column() {
    assert_eq!(SECOND.text(Label::TabHome), "Главная");
    assert_eq!(SECOND.fill(Label::FilesFree, &["3 GB"]), "свободно 3 GB");
    assert_eq!(SECOND.fill(Label::AmountOf, &["1", "2"]), "1 из 2");
    assert_eq!(SECOND.fill(Label::NandRename, &["a", "b"]), "Rename a to b");
}

#[test]
fn lists_are_joined_by_their_pattern() {
    assert_eq!(SECOND.join(Label::ListPair, &["a", "b", "c"]), "a, b, c");
    assert_eq!(SECOND.join(Label::ListPair, &["a"]), "a");
    assert_eq!(SECOND.join::<&str>(Label::ListPair, &[]), "");
}

#[test]
fn numbered_gaps_take_their_values_in_any_order() {
    let fills = ["3 GB", "32 GB"];
    assert_eq!(Language::DEFAULT.fill(Label::StorageFreeOf, &fills), "3 GB free of 32 GB");
    assert_eq!(SECOND.fill(Label::StorageFreeOf, &fills), "из 32 GB свободно 3 GB");
    assert_eq!(SECOND.fill(Label::StorageFreeOf, &["3 GB"]), "из  свободно 3 GB");
}

#[test]
fn named_gaps_take_their_values_in_the_default_order() {
    assert_eq!(Language::DEFAULT.fill(Label::LogDavCopied, &["/a", "/b"]), "COPY /a to /b");
    assert_eq!(SECOND.fill(Label::LogDavCopied, &["/a", "/b"]), "/b ← /a");
    assert_eq!(table::names("COPY {path} to {target} {}"), ["path", "target"]);
    assert_eq!(table::numbered("{target} ← {path}", &["path", "target"]), "{2} ← {1}");
}

#[test]
fn counts_take_the_form_their_language_names() {
    let items = |language: Language| [1, 2, 5, 11, 21, 22].map(|n| language.locale().counted(Label::CountItems, n));
    assert_eq!(items(Language::DEFAULT), ["1 item", "2 items", "5 items", "11 items", "21 items", "22 items"]);
    let russian = ["1 элемент", "2 элемента", "5 элементов", "11 элементов", "21 элемент", "22 элемента"];
    assert_eq!(items(SECOND), russian);
    assert_eq!([1, 21].map(|n| SECOND.locale().counted(Label::CountFiles, n)), ["1 file", "21 files"]);
}

#[test]
fn numbers_take_the_marks_their_language_names() {
    let written = |locale: Locale| locale.marks.number(1_234_567.8, 1);
    assert_eq!(written(Language::DEFAULT.locale()), "1,234,567.8");
    assert_eq!(written(SECOND.locale()), "1\u{a0}234\u{a0}567,8");
    // A chosen format beats the language.
    assert_eq!(written(Locale::new(SECOND, NumberFormat::CommaPoint)), "1,234,567.8");
    assert_eq!(written(Locale::new(SECOND, NumberFormat::NoneComma)), "1234567,8");
    assert_eq!(SECOND.locale().counted(Label::CountItems, 1500), "1\u{a0}500 элементов");
}

#[test]
fn the_pseudo_language_runs_longer_and_keeps_gaps_forms_and_marks() {
    assert_eq!(pseudo::text("Home"), "Hóméàë");
    assert_eq!(pseudo::text("{size} free"), "{size} frééàë");
    assert_eq!(pseudo::text("{} item|{} items"), "{} ítémàë|{} ítémsàë");
    assert_eq!([pseudo::text("."), pseudo::text("{}, {}")], [".", "{}, {}"]);
    let table =
        pseudo::added(table::parse("crafted", &format!("{HEADER}{NAME}{RULES}tab_home\tSMALL\t60\t10\tHome\t\n")));
    assert_eq!((table.codes.len(), table.offered), (3, 2));
    assert_eq!(table.plurals.as_deref(), Some(&["one_other", "one_few_many", "one_other"].map(String::from)[..]));
    assert_eq!(table.rows[1].texts, ["Home", "", "Hóméàë"]);
}

#[test]
fn each_rule_has_as_many_forms_as_the_table_says() {
    for (rule, (name, forms)) in Plural::ALL.into_iter().zip(table::PLURALS) {
        let most = (0..1000).map(|n| rule.form(n)).max().unwrap();
        assert_eq!(most + 1, forms, "{name}");
    }
}

#[test]
fn labels_keep_their_layout() {
    assert_eq!([Label::ALL[0].key(), Label::ALL[1].key()], ["language_name", "tab_home"]);
    assert_eq!((Label::TabHome.face_name(), Label::TabHome.px(), Label::TabHome.letters()), (FaceName::Small, 60, 10));
}

/// Ten pixels a letter; no `¤` glyph.
struct Even;

impl table::Drawing for Even {
    fn width(&self, _: &str, text: &str) -> i32 {
        10 * text.chars().count() as i32
    }

    fn has_glyph(&self, _: &str, character: char) -> bool {
        character != '¤'
    }
}

#[test]
fn the_checks_catch_a_text_too_wide_undrawn_or_missing() {
    let rows = "tab_home\tSMALL\t60\t10\tHome\tГлавная\nfiles_free\tSMALL\t76\t12\t{} free\t¤ {}\n";
    let table = table::parse(
        "crafted",
        &format!("{HEADER}{NAME}{RULES}{rows}count_items\tSMALL\t100\t16\t{{}} item|{{}} items\t\n"),
    );
    let drawn = [
        "crafted line 4: `tab_home` needs 70 px of 60 in `ru`",
        "crafted line 5: `files_free` in `ru` needs ¤ in SMALL",
    ];
    assert_eq!(table.drawing_problems(&Even), drawn);
    assert_eq!(table.untranslated(), ["crafted line 6: `count_items` has no `ru` text"]);
    assert_eq!(table::without_gaps("{2} из {1}|{} x"), " из | x");
}

/// The build's faults in `rows` after the language rows.
fn problems(rows: &str) -> Vec<String> {
    table::parse("crafted", &format!("{HEADER}{NAME}{RULES}{rows}")).problems()
}

#[test]
fn the_build_refuses_a_column_that_breaks_the_code() {
    assert!(problems("").is_empty());
    let gaps = problems("amount_of\tBOLD\t110\t15\t{} of {}\t{} из\n");
    assert_eq!(gaps, ["crafted line 4: `amount_of` has other gaps in `ru`"]);
    let blank = problems("tab_home\tSMALL\t60\t10\t\tГлавная\n");
    assert_eq!(blank, ["crafted line 4: `tab_home` has no `en` text"]);
    let forms = problems("count_items\tSMALL\t100\t16\t{} item|{} items\t{} элемент|{} элемента\n");
    assert_eq!(forms, ["crafted line 4: `count_items` has 2 forms in `ru`, its plural rule takes 3"]);
    let swapped = problems("storage_free_of\tSMALL\t140\t23\t{} free of {}\tиз {2} свободно {1}\n");
    assert!(swapped.is_empty(), "{swapped:?}");
    for wrong in ["{2} {2}", "{} {2}", "{1} {3}", "{0} {1}", "{1} {2"] {
        let gaps = problems(&format!("storage_free_of\tSMALL\t140\t23\t{{}} free of {{}}\t{wrong}\n"));
        assert_eq!(gaps, ["crafted line 4: `storage_free_of` has other gaps in `ru`"], "{wrong}");
    }
    let named = |ru: &str| problems(&format!("log_moved\tSMALL\t316\t53\tMOVE {{path}} to {{target}}\t{ru}\n"));
    assert!(named("{target} ← {path}").is_empty());
    for wrong in ["{target} ← {from}", "{target} ← {target}", "{} ← {}", "{2} ← {1}", "{target}"] {
        assert_eq!(named(wrong), ["crafted line 4: `log_moved` has other gaps in `ru`"], "{wrong}");
    }
    let twice = problems("log_moved\tSMALL\t316\t53\tMOVE {path} to {path}\t\n");
    assert_eq!(twice, ["crafted line 4: `log_moved` has other gaps in `en`"]);
    let mixed = problems("log_moved\tSMALL\t316\t53\tMOVE {path} to {}\t\n");
    assert_eq!(mixed, ["crafted line 4: `log_moved` has other gaps in `en`"]);
    let gapped = problems("log_moved\tSMALL\t316\t53\t{path} → {target}\t\n");
    assert_eq!(gapped, ["crafted line 4: `log_moved` holds only gaps; its words belong in the row"]);
    let plain = problems("tab_home\tSMALL\t60\t10\tHome\tГлав|ная\n");
    assert_eq!(plain, ["crafted line 4: `tab_home` has 2 forms in `ru`, its plural rule takes 1"]);
}

#[test]
fn the_build_refuses_a_column_without_its_name_or_rule() {
    let parsed = |rows: &str| table::parse("crafted", &format!("{HEADER}{rows}")).problems();
    assert_eq!(parsed(RULES), ["crafted: no `language_name` row"]);
    assert_eq!(parsed(NAME), ["crafted: no `language_plural` row"]);
    let unnamed = parsed(&format!("language_name\tBOLD\t170\t23\tEnglish\t\n{RULES}"));
    assert_eq!(unnamed, ["crafted line 2: `ru` has no own name"]);
    let unruled = parsed(&format!("{NAME}language_plural\t-\t-\t-\tone_other\tsome\n"));
    assert_eq!(unruled, ["crafted: `ru` has no plural rule `some`"]);
}
