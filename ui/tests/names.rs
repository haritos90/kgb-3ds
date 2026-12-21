use ui::font::BOLD;
use ui::lang::NumberFormat;
use ui::screens::{NAMES_ROOM, listed};
use ui::{Language, Locale};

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
