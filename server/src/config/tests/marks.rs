//! The number format's key, and the former marks it replaced.

use super::*;

/// Each format's word, in list order.
const WORDS: [&str; 8] = [
    "language",
    "comma_point",
    "point_comma",
    "space_comma",
    "apostrophe_point",
    "space_point",
    "none_point",
    "none_comma",
];

#[test]
fn the_number_format_is_saved_only_once_chosen() {
    assert!(!serialize(&Settings::default()).contains("number_format"));
    for (word, number_format) in WORDS.into_iter().zip(NumberFormat::ALL).skip(1) {
        let chosen = Settings { number_format, ..Settings::default() };
        assert!(serialize(&chosen).contains(&format!("\nnumber_format={word}\n")), "{word}");
        assert_eq!(parse(&format!("number_format={word}")).number_format, number_format);
    }
    assert_eq!(parse("number_format=dot").number_format, NumberFormat::ByLanguage);
}

/// The format an earlier release's file carries over to.
fn carried(text: &str) -> NumberFormat {
    parse(text).number_format
}

#[test]
fn every_former_pair_of_marks_carries_over_to_its_format() {
    let [by_language, comma_point, point_comma, space_comma, apostrophe_point, space_point, none_point, none_comma] =
        NumberFormat::ALL;
    let groups = ["language", "none", "space", "point", "comma", "apostrophe"];
    let table = [
        ("language", [by_language, none_point, space_point, none_point, comma_point, apostrophe_point]),
        ("point", [comma_point, none_point, space_point, none_point, comma_point, apostrophe_point]),
        ("comma", [none_comma, none_comma, space_comma, point_comma, none_comma, space_comma]),
    ];
    for (decimal, formats) in table {
        let read = groups.map(|group| carried(&format!("decimal={decimal}\nthousands={group}")));
        assert_eq!(read, formats, "decimal={decimal}");
    }
    // A missing key or an unknown word: by language.
    assert_eq!(carried("decimal=comma"), none_comma);
    assert_eq!(carried("thousands=space"), space_point);
    assert_eq!(carried("decimal=space\nthousands=thin"), by_language);
}

#[test]
fn the_formats_own_key_wins_and_the_former_ones_are_not_written() {
    assert_eq!(carried("number_format=comma_point\ndecimal=comma\nthousands=point"), NumberFormat::CommaPoint);
    let saved = serialize(&parse("decimal=comma\nthousands=point"));
    assert!(saved.contains("\nnumber_format=point_comma\n"), "{saved}");
    assert!(!saved.contains("decimal") && !saved.contains("thousands"), "{saved}");
}
