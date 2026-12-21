//! Every row of the decision table, and validators.

use super::*;

const LENGTH: u64 = 1_000_000;
const KEPT: u64 = 500_000;
/// When the kept file last changed, in seconds.
const CHANGED: u64 = 1_764_583_200;

/// `at` as a site writes it.
fn stamp(at: u64) -> String {
    time::http_date(at).to_string()
}

/// An hour later, as a site stamps its answer.
fn later() -> String {
    stamp(CHANGED + 3600)
}

/// The change's date in another spelling, from its parts.
fn spelled(spell: impl Fn(&[&str]) -> String) -> String {
    let date = stamp(CHANGED);
    spell(&date.split(' ').collect::<Vec<_>>())
}

/// Where the kept bytes came from.
const HOP: Hop = [7; 32];

fn tagged() -> Proof {
    Proof { from: KEPT, length: LENGTH, validator: Validator::Tag("\"v1\"".into()), hop: HOP }
}

fn dated() -> Proof {
    Proof { from: KEPT, length: LENGTH, validator: Validator::Modified(stamp(CHANGED)), hop: HOP }
}

/// The exact rest of the kept file, tag `"v1"`.
fn rest() -> Said {
    Said {
        status: STATUS_PARTIAL,
        tag: Some("\"v1\"".into()),
        range: Some(format!("bytes {KEPT}-{}/{LENGTH}", LENGTH - 1)),
        ..Said::default()
    }
}

fn whole(status: u16) -> Said {
    Said { status, ..Said::default() }
}

const REST_LENGTH: Option<u64> = Some(LENGTH - KEPT);

#[test]
fn a_plain_get_starts_on_a_whole_file_and_refuses_anything_else() {
    assert_eq!(decide(None, &whole(200), Some(LENGTH), &HOP), Decision::Start);
    assert_eq!(decide(None, &rest(), REST_LENGTH, &HOP), Decision::Refuse);
    assert_eq!(decide(None, &whole(416), None, &HOP), Decision::Refuse);
}

#[test]
fn a_whole_file_answering_a_resume_starts_again_from_zero() {
    let changed = Said { tag: Some("\"v2\"".into()), ..whole(200) };
    assert_eq!(decide(Some(&tagged()), &changed, Some(1_200_000), &HOP), Decision::Start);
    assert_eq!(decide(Some(&tagged()), &whole(200), None, &HOP), Decision::Start);
}

#[test]
fn the_exact_rest_with_the_same_strong_tag_continues() {
    assert_eq!(decide(Some(&tagged()), &rest(), REST_LENGTH, &HOP), Decision::Continue);
    // A chunked rest has no length; its range frames it.
    assert_eq!(decide(Some(&tagged()), &rest(), None, &HOP), Decision::Continue);
}

#[test]
fn the_exact_rest_from_another_place_starts_again() {
    assert_eq!(decide(Some(&tagged()), &rest(), REST_LENGTH, &[8; 32]), Decision::Again);
}

#[test]
fn a_rest_of_another_whole_length_starts_again() {
    let range = Some(format!("bytes {KEPT}-1199999/1200000"));
    assert_eq!(decide(Some(&tagged()), &Said { range, ..rest() }, None, &HOP), Decision::Again);
}

#[test]
fn the_exact_rest_with_the_same_date_continues() {
    let said = Said { tag: None, modified: Some(stamp(CHANGED)), ..rest() };
    assert_eq!(decide(Some(&dated()), &said, REST_LENGTH, &HOP), Decision::Continue);
}

#[test]
fn a_rest_starting_before_or_after_the_part_starts_again() {
    for first in [KEPT - 1, KEPT + 1] {
        let said = Said { range: Some(format!("bytes {first}-{}/{LENGTH}", LENGTH - 1)), ..rest() };
        assert_eq!(decide(Some(&tagged()), &said, None, &HOP), Decision::Again, "{first}");
    }
}

#[test]
fn a_rest_without_a_readable_range_starts_again() {
    let ranges = [
        None,
        Some(format!("bytes {KEPT}-{}/*", LENGTH - 1)),
        Some(format!("bytes={KEPT}-{}/{LENGTH}", LENGTH - 1)),
        Some(format!("items {KEPT}-{}/{LENGTH}", LENGTH - 1)),
        Some(format!("bytes +{KEPT}-{}/{LENGTH}", LENGTH - 1)),
        Some(format!("bytes {KEPT}-/{LENGTH}")),
        Some("bytes 500000-99999999999999999999999/1000000".into()),
    ];
    for range in ranges {
        let said = Said { range: range.clone(), ..rest() };
        assert_eq!(decide(Some(&tagged()), &said, None, &HOP), Decision::Again, "{range:?}");
    }
}

#[test]
fn a_rest_ending_short_of_the_file_starts_again() {
    let said = Said { range: Some(format!("bytes {KEPT}-899999/{LENGTH}")), ..rest() };
    assert_eq!(decide(Some(&tagged()), &said, Some(400_000), &HOP), Decision::Again);
    assert_eq!(decide(Some(&tagged()), &said, None, &HOP), Decision::Again, "no stated length");
}

#[test]
fn a_changed_whole_length_starts_again() {
    let said = Said { range: Some(format!("bytes {KEPT}-1199999/1200000")), ..rest() };
    assert_eq!(decide(Some(&tagged()), &said, Some(700_000), &HOP), Decision::Again);
}

#[test]
fn a_stated_length_other_than_the_rest_starts_again() {
    for stated in [LENGTH - KEPT - 1, LENGTH - KEPT + 1, LENGTH] {
        assert_eq!(decide(Some(&tagged()), &rest(), Some(stated), &HOP), Decision::Again, "{stated}");
    }
}

#[test]
fn a_changed_tag_starts_again() {
    let said = Said { tag: Some("\"v2\"".into()), ..rest() };
    assert_eq!(decide(Some(&tagged()), &said, REST_LENGTH, &HOP), Decision::Again);
}

#[test]
fn a_weak_tag_starts_again_even_when_it_repeats_the_name() {
    let said = Said { tag: Some("W/\"v1\"".into()), ..rest() };
    assert_eq!(decide(Some(&tagged()), &said, REST_LENGTH, &HOP), Decision::Again);
    let weak = Proof { validator: Validator::Tag("W/\"v1\"".into()), ..tagged() };
    let repeated = Said { tag: Some("W/\"v1\"".into()), ..rest() };
    assert_eq!(decide(Some(&weak), &repeated, REST_LENGTH, &HOP), Decision::Again);
}

#[test]
fn a_rest_naming_no_validator_starts_again() {
    let said = Said { tag: None, ..rest() };
    assert_eq!(decide(Some(&tagged()), &said, REST_LENGTH, &HOP), Decision::Again);
    assert_eq!(decide(Some(&dated()), &said, REST_LENGTH, &HOP), Decision::Again);
}

#[test]
fn a_changed_date_starts_again() {
    let said = Said { tag: None, modified: Some(later()), ..rest() };
    assert_eq!(decide(Some(&dated()), &said, REST_LENGTH, &HOP), Decision::Again);
}

#[test]
fn a_coded_rest_starts_again() {
    for coding in ["gzip", "br", "identity, gzip"] {
        let said = Said { encoding: Some(coding.into()), ..rest() };
        assert_eq!(decide(Some(&tagged()), &said, None, &HOP), Decision::Again, "{coding}");
    }
    let plain = Said { encoding: Some("Identity".into()), ..rest() };
    assert_eq!(decide(Some(&tagged()), &plain, REST_LENGTH, &HOP), Decision::Continue);
}

#[test]
fn a_head_that_says_two_things_starts_again() {
    let said = Said { is_doubled: true, ..rest() };
    assert_eq!(decide(Some(&tagged()), &said, REST_LENGTH, &HOP), Decision::Again);
}

#[test]
fn past_the_end_starts_again() {
    let said = Said { range: Some(format!("bytes */{LENGTH}")), ..whole(416) };
    assert_eq!(decide(Some(&tagged()), &said, None, &HOP), Decision::Again);
}

#[test]
fn other_statuses_use_no_byte() {
    for status in [204, 304, 404, 503] {
        assert_eq!(decide(Some(&tagged()), &whole(status), Some(0), &HOP), Decision::Refuse, "{status}");
        assert_eq!(decide(None, &whole(status), Some(0), &HOP), Decision::Refuse, "{status}");
    }
}

#[test]
fn a_proof_with_nothing_to_ask_never_continues() {
    for from in [0, LENGTH, LENGTH + 1] {
        let proof = Proof { from, ..tagged() };
        assert_eq!(proof.rest(), None, "{from}");
        let range = format!("bytes {from}-{}/{LENGTH}", LENGTH - 1);
        let said = Said { range: Some(range), ..rest() };
        assert_eq!(decide(Some(&proof), &said, None, &HOP), Decision::Again, "{from}");
    }
    let asked = tagged().rest().unwrap_or_else(|| panic!("a kept part asks"));
    assert_eq!((asked.from, asked.validator.as_str()), (KEPT, "\"v1\""));
}

#[test]
fn only_a_strong_tag_or_a_settled_date_proves_a_file() {
    let proved = |said: Said| validator_of(&Said { status: 200, ..said });
    let tag = |text: &str| Said { tag: Some(text.into()), ..Said::default() };
    let date = |modified: &str, date: Option<&str>| Said {
        modified: Some(modified.into()),
        date: date.map(str::to_string),
        ..Said::default()
    };
    assert_eq!(proved(tag("\"v1\"")), Some(Validator::Tag("\"v1\"".into())));
    for odd in ["W/\"v1\"", "v1", "\"v1", "\"a\"b\"", "\"\u{7}\"", &format!("\"{}\"", "a".repeat(MOST_VALIDATOR_BYTES))]
    {
        assert_eq!(proved(tag(odd)), None, "{odd:?}");
    }
    let weak_and_dated = Said { tag: Some("W/\"v1\"".into()), ..date(&stamp(CHANGED), Some(&later())) };
    assert_eq!(proved(weak_and_dated), None, "a tag rules a date out");
    assert_eq!(proved(date(&stamp(CHANGED), Some(&later()))), Some(Validator::Modified(stamp(CHANGED))));
    assert_eq!(proved(date(&stamp(CHANGED), Some(&stamp(CHANGED + 1)))), Some(Validator::Modified(stamp(CHANGED))));
    assert_eq!(proved(date(&stamp(CHANGED), Some(&stamp(CHANGED)))), None, "changed within its second");
    assert_eq!(proved(date(&stamp(CHANGED), None)), None);
    let rfc850 = spelled(|part| format!("Monday, {}-{}-{} {} GMT", part[1], part[2], &part[3][2..], part[4]));
    let asctime =
        spelled(|part| format!("Mon {} {:>2} {} {}", part[2], part[1].trim_start_matches('0'), part[4], part[3]));
    let weekday = spelled(|part| format!("Tue, {}", part[1..].join(" ")));
    assert_eq!(stamp(CHANGED).split(' ').next(), Some("Mon,"));
    for odd in [rfc850, asctime, weekday] {
        assert_eq!(proved(date(&odd, Some(&later()))), None, "{odd}");
    }
    assert_eq!(proved(Said { is_doubled: true, ..tag("\"v1\"") }), None);
    assert_eq!(proved(Said::default()), None);
}
