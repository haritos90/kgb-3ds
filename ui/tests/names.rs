#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use std::sync::Arc;

use support::{bottom, sample};
use ui::canvas::record;
use ui::font::{BODY, BOLD};
use ui::lang::NumberFormat;
use ui::model::{Line, Tone};
use ui::screens::{
    NAMES_ROOM, NameRoom, file_name, leaving, listed, listed_files, listed_first, naming, naming_files, renaming,
    told_apart,
};
use ui::{Label, Language, Locale};

const LANG: Language = Language::DEFAULT;

#[test]
fn names_that_fit_are_all_listed() {
    assert_eq!(listed(&["17694r2.zip", "5985.zip"], LANG.locale()), "17694r2.zip, 5985.zip");
    assert_eq!(listed(&[], LANG.locale()), "");
    let long = "A very long name that cannot fit on one line of the sheet at all.cia";
    assert_eq!(listed(&[long], LANG.locale()), long);
}

#[test]
fn the_rest_is_counted_and_the_line_fits() {
    let names: Vec<String> = (0..120).map(|i| format!("Package number {i}.cia")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let line = listed(&names, LANG.locale());
    assert!(line.starts_with("Package number 0.cia"), "{line}");
    assert!(line.ends_with(" more"), "{line}");
    assert!(line.contains("Package number 1.cia") || line.ends_with(" … and 119 more"), "{line}");
    assert!(BOLD.width(&line) <= NAMES_ROOM, "{line}");
    let two = listed(&[names[0], "Another name that is far too long to sit beside the first one.cia"], LANG.locale());
    assert!(two.ends_with(" … and 1 more"), "{two}");
}

#[test]
fn thousands_of_names_end_in_a_count() {
    let names: Vec<String> = (0..2000).map(|i| format!("Package number {i}.cia")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let line = listed(&names, LANG.locale());
    assert!(line.ends_with(" more") && BOLD.width(&line) <= NAMES_ROOM, "{line}");
}

#[test]
fn the_count_left_out_takes_the_marks() {
    let names: Vec<String> = (0..2000).map(|i| format!("Package number {i}.cia")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let spaced = listed(&names, Locale::new(LANG, NumberFormat::SpacePoint));
    let grouped = listed(&names, LANG.locale());
    assert!(spaced.contains('\u{a0}') && !spaced.contains(','.to_string().repeat(2).as_str()), "{spaced}");
    assert!(grouped.rsplit(' ').nth(1).is_some_and(|count| count.contains(',') || count.len() < 4), "{grouped}");
}

#[test]
fn a_delete_question_names_or_counts_every_file_within_its_rows() {
    let files: Vec<String> = (0..9).map(|at| format!("/tool-{at}.nds")).collect();
    let files: Vec<&str> = files.iter().map(String::as_str).collect();
    let text = |lines: &[Line]| lines.iter().map(|line| line.text.clone()).collect::<Vec<_>>();
    let asked = |warnings: &[&str], count: usize, left: &[&str]| {
        let warnings = warnings.iter().map(|words| Line::new(*words, Tone::Warn)).collect();
        text(&leaving(warnings, &files[..count], left, LANG.locale()))
    };
    assert_eq!(asked(&[], 6, &[]), files[..6]);
    assert_eq!(asked(&[], 7, &[])[4..], ["/tool-4.nds", "… and 2 more"]);
    assert_eq!(asked(&["Lost"], 9, &["/a", "/b"]), ["Lost", files[0], files[1], "… and 7 more", "Stays:", "/a, /b"]);
    // A second warning of two rows would hide the files.
    let long = "Words that go on and on until they need another row to end";
    assert_eq!(asked(&["Lost", long], 9, &["/a"])[..2], ["Lost", files[0]]);
}

#[test]
fn a_line_names_what_fits_after_its_own_words() {
    let line = |names: &[&str], count| naming(Label::PlanDeletes, names, count, LANG.locale());
    assert_eq!(line(&["lantern.3dsx"], 1), "Deletes lantern.3dsx");
    assert_eq!(line(&["lantern.3dsx", "a.cfg"], 2), "Deletes lantern.3dsx, a.cfg");
    let names: Vec<String> = (0..20).map(|at| format!("lantern-{at}.bin")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let long = line(&names, 3000);
    assert!(long.starts_with("Deletes lantern-0.bin") && long.ends_with(" more"), "{long}");
    assert!(BODY.width(&long) <= Label::PlanDeletes.px(), "{long}");
    let one = line(&["a-name-far-too-long-for-one-line-of-any-sheet-of-the-store.3dsx"], 1);
    assert!(one.contains("…") && one.ends_with("store.3dsx") && BODY.width(&one) <= Label::PlanDeletes.px(), "{one}");
}

#[test]
fn a_counted_line_takes_the_form_of_its_count() {
    let line = |names: &[&str]| naming(Label::PlanStartFiles, names, names.len(), LANG.locale());
    assert_eq!(line(&["boot.firm"]), "Changes a start-up file: boot.firm");
    assert_eq!(line(&["a", "b"]), "Changes start-up files: a, b");
}

#[test]
fn a_bounded_list_counts_those_it_does_not_hold() {
    assert_eq!(listed_first(&["a.bin", "b.bin"], 2, LANG.locale()), "a.bin, b.bin");
    assert!(listed_first(&["a.bin", "b.bin"], 40, LANG.locale()).ends_with(" … and 38 more"));
}

/// Longer than any line has room for.
const SAVE: &str = "Harbor Lights - The Keeper of the Northern Road (Europe) (En,Fr,De) (Rev 12).sav";

#[test]
fn a_questions_file_name_is_drawn_with_its_ending() {
    for (question, room) in [
        ("browse-ask-delete-icon", NameRoom::Heading),
        ("browse-ask-paste-taken", NameRoom::Heading),
        ("titles-panel-ask-name-launch", NameRoom::BesideIcon),
    ] {
        let mut screen = sample(question);
        Arc::make_mut(screen.prompt.as_mut().unwrap()).name = file_name(SAVE, room);
        record::start();
        bottom(&screen);
        let (lost, drawn) = record::finish_with_texts();
        let lost: Vec<_> = lost.iter().filter(|clip| clip.whole.starts_with("Harbor")).collect();
        assert!(lost.is_empty(), "{question}: shortened again: {lost:?}");
        let shown = drawn.iter().find(|drawn| drawn.text.starts_with("Harbor")).unwrap();
        assert!(shown.text.contains('…') && shown.text.ends_with("12).sav"), "{question}: {}", shown.text);
    }
}

#[test]
fn a_file_name_that_fits_stays_whole() {
    let rooms = [
        NameRoom::Heading,
        NameRoom::BesideIcon,
        NameRoom::Keys,
        NameRoom::Title("Options"),
        NameRoom::Note,
        NameRoom::Notice,
    ];
    for room in rooms {
        assert_eq!(file_name("boot.firm", room), "boot.firm");
        let short = file_name(&SAVE.repeat(3), room);
        assert!(short.starts_with("Harbor") && short.ends_with(").sav") && short.len() < SAVE.len(), "{short}");
    }
}

#[test]
fn one_file_keeps_its_ending_and_several_are_counted() {
    let locale = LANG.locale();
    assert!(listed_files(&[SAVE], locale).ends_with("12).sav"));
    assert_eq!(listed_files(&["a.cia", "b.cia"], locale), "a.cia, b.cia");
    assert!(listed_files(&[SAVE, "b.cia"], locale).ends_with(" … and 1 more"));
}

#[test]
fn a_line_shortens_its_longest_file_name_first() {
    let line = |from, to| naming_files(Label::NandRename, &[from, to], NameRoom::Heading, LANG);
    assert_eq!(line("a.nds", "b.nds"), "Rename a.nds to b.nds");
    let (long, both) = (line(SAVE, "b.nds"), line(SAVE, SAVE));
    assert!(long.contains(".sav to ") && long.ends_with(" to b.nds"), "{long}");
    assert!(both.contains(".sav to ") && both.ends_with(").sav"), "{both}");
    assert!([long, both].iter().all(|line| BODY.width(line) <= NAMES_ROOM));
}

/// A long name, then the same with `old` changed.
fn changed(old: &str, new: &str) -> [String; 2] {
    [SAVE.into(), SAVE.replacen(old, new, 1)]
}

/// Long names, and how the parts that differ start.
fn pairs() -> Vec<([String; 2], [&'static str; 2])> {
    let long = format!("{} {SAVE}", &SAVE.repeat(2)[..150]);
    vec![
        (changed("12", "13"), ["12", "13"]),
        (changed(".sav", ".bak"), [".sav", ".bak"]),
        (changed("Keeper", "Baker"), ["Ke", "Ba"]),
        (changed("Road", "Road (2)"), ["Eu", "2)"]),
        (changed("Harbor", "Lantern"), ["Har", "Lan"]),
        ([long.clone(), long.replacen("Northern Road ", "Southern Road ", 1)], ["No", "So"]),
        (changed("(Eu", "(Ja").map(|name| name.replace(' ', "_")), ["Eu", "Ja"]),
    ]
}

#[test]
fn two_names_on_one_row_show_where_they_differ() {
    for (names, parts) in pairs() {
        let line = naming_files(Label::NandRename, &names.each_ref().map(String::as_str), NameRoom::Keys, LANG);
        let (from, to) = line.split_once(" to ").unwrap();
        assert!(from.contains(parts[0]) && to.contains(parts[1]), "{line}");
    }
    let revised = changed("12", "13");
    let line = naming_files(Label::NandRename, &revised.each_ref().map(String::as_str), NameRoom::Keys, LANG);
    assert!(line.contains("Har") && line.contains("…12).sav to Har") && line.ends_with("…13).sav"), "{line}");
}

#[test]
fn a_name_that_the_other_goes_on_from_keeps_its_own_ending() {
    let longer = format!("{SAVE} (kept beside the old one).sav");
    let line = naming_files(Label::NandRename, &[SAVE, &longer], NameRoom::Keys, LANG);
    let (from, to) = line.split_once(" to ").unwrap();
    assert!(from.starts_with("Rename Har") && from.ends_with(").sav") && to.contains(" ("), "{line}");
}

#[test]
fn a_new_name_is_whole_on_two_rows_or_shows_where_it_differs() {
    let say = |name: &str| LANG.fill(Label::PromptRenameNewName, &[name]);
    for (names, parts) in pairs() {
        for room in [NameRoom::Heading, NameRoom::BesideIcon] {
            let [old, new] = renaming(names.each_ref().map(String::as_str), room, say);
            assert!(old.contains(parts[0]) && new.contains(parts[1]), "{old}\n{new}");
            assert!(BODY.width(&old) <= NAMES_ROOM && BODY.width(&new) <= 2 * NAMES_ROOM, "{old}\n{new}");
        }
    }
    let revised = changed("12", "13");
    let short = revised.each_ref().map(|name| &name[15..]);
    assert_eq!(renaming(short, NameRoom::Heading, say)[1], say(short[1]));
}

#[test]
fn names_alike_or_short_are_cut_as_one_alone_is() {
    let rooms = || [NameRoom::Heading, NameRoom::Tick("Keep both")];
    let alone = |names: [&str; 2]| [0, 1].map(|at| file_name(names[at], rooms()[at]));
    for names in [[SAVE, SAVE], ["a.sav", "a (2).sav"], ["Harbor", SAVE]] {
        assert_eq!(told_apart(names, rooms()), alone(names));
    }
}
