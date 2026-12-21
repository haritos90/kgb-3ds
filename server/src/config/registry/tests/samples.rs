//! Only By language writes a sample beside its name.

use super::*;

/// The number the cards write.
const SAMPLE: f64 = 1_234_567.8;

/// What each option of `key`'s list writes beside it.
fn samples(key: &str, settings: &Settings) -> Vec<Option<String>> {
    let entry = entry(key);
    let offer = entry.offer(settings, &Settings::default());
    offer.values.iter().map(|value| entry.sample(settings, *value)).collect()
}

#[test]
fn each_format_reads_as_the_number_its_card_writes() {
    let entry = entry("number_format");
    for value in entry.offer(&board(), &board()).values {
        let mut chosen = board();
        entry.set(&mut chosen, value);
        let written = chosen.locale().marks.number(SAMPLE, 1);
        assert_eq!(entry.text(value, card(), chosen.locale()), written);
        let named = if chosen.number_format == NumberFormat::ByLanguage { "By language" } else { &written };
        for spot in [Spot::Row, Spot::List] {
            assert_eq!(entry.text(value, spot, board().locale()), named, "{value:?}");
        }
    }
}

#[test]
fn by_language_writes_the_languages_sample_beside_its_name() {
    let beside = [Some("1,234,567.8".to_string()), None, None, None, None, None, None, None];
    assert_eq!(samples("number_format", &board()), beside);
    let space_comma = Settings { number_format: NumberFormat::SpaceComma, ..board() };
    assert_eq!(samples("number_format", &space_comma), beside);
}

#[test]
fn no_other_list_carries_a_sample() {
    let settings = board();
    for entry in ENTRIES.iter().filter(|entry| entry.key != "number_format") {
        assert!(samples(entry.key, &settings).iter().all(Option::is_none), "{}", entry.key);
    }
}
