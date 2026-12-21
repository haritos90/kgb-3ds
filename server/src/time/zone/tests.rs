use super::*;

/// Changeovers from the system's zone database: seconds, offset before, after.
type Changes = [(u64, i16, i16)];

const BERLIN: [(u64, i16, i16); 14] = [
    (1_711_846_800, 60, 120),
    (1_729_990_800, 120, 60),
    (1_743_296_400, 60, 120),
    (1_761_440_400, 120, 60),
    (1_774_746_000, 60, 120),
    (1_792_890_000, 120, 60),
    (1_806_195_600, 60, 120),
    (1_824_944_400, 120, 60),
    (1_837_645_200, 60, 120),
    (1_856_394_000, 120, 60),
    (1_869_094_800, 60, 120),
    (1_887_843_600, 120, 60),
    (1_901_149_200, 60, 120),
    (1_919_293_200, 120, 60),
];
const NEW_YORK: [(u64, i16, i16); 14] = [
    (1_710_054_000, -300, -240),
    (1_730_613_600, -240, -300),
    (1_741_503_600, -300, -240),
    (1_762_063_200, -240, -300),
    (1_772_953_200, -300, -240),
    (1_793_512_800, -240, -300),
    (1_805_007_600, -300, -240),
    (1_825_567_200, -240, -300),
    (1_836_457_200, -300, -240),
    (1_857_016_800, -240, -300),
    (1_867_906_800, -300, -240),
    (1_888_466_400, -240, -300),
    (1_899_356_400, -300, -240),
    (1_919_916_000, -240, -300),
];
const SYDNEY: [(u64, i16, i16); 14] = [
    (1_712_419_200, 660, 600),
    (1_728_144_000, 600, 660),
    (1_743_868_800, 660, 600),
    (1_759_593_600, 600, 660),
    (1_775_318_400, 660, 600),
    (1_791_043_200, 600, 660),
    (1_806_768_000, 660, 600),
    (1_822_492_800, 600, 660),
    (1_838_217_600, 660, 600),
    (1_853_942_400, 600, 660),
    (1_869_667_200, 660, 600),
    (1_885_996_800, 600, 660),
    (1_901_721_600, 660, 600),
    (1_917_446_400, 600, 660),
];
const AUCKLAND: [(u64, i16, i16); 14] = [
    (1_712_412_000, 780, 720),
    (1_727_532_000, 720, 780),
    (1_743_861_600, 780, 720),
    (1_758_981_600, 720, 780),
    (1_775_311_200, 780, 720),
    (1_790_431_200, 720, 780),
    (1_806_760_800, 780, 720),
    (1_821_880_800, 720, 780),
    (1_838_210_400, 780, 720),
    (1_853_330_400, 720, 780),
    (1_869_660_000, 780, 720),
    (1_885_384_800, 720, 780),
    (1_901_714_400, 780, 720),
    (1_916_834_400, 720, 780),
];
const LONDON: [(u64, i16, i16); 4] =
    [(1_774_746_000, 0, 60), (1_792_890_000, 60, 0), (1_806_195_600, 0, 60), (1_824_944_400, 60, 0)];
const ATHENS: [(u64, i16, i16); 4] =
    [(1_774_746_000, 120, 180), (1_792_890_000, 180, 120), (1_806_195_600, 120, 180), (1_824_944_400, 180, 120)];
const LOS_ANGELES: [(u64, i16, i16); 4] = [
    (1_772_964_000, -480, -420),
    (1_793_523_600, -420, -480),
    (1_805_018_400, -480, -420),
    (1_825_578_000, -420, -480),
];
const ANCHORAGE: [(u64, i16, i16); 4] = [
    (1_772_967_600, -540, -480),
    (1_793_527_200, -480, -540),
    (1_805_022_000, -540, -480),
    (1_825_581_600, -480, -540),
];
const HALIFAX: [(u64, i16, i16); 4] = [
    (1_772_949_600, -240, -180),
    (1_793_509_200, -180, -240),
    (1_805_004_000, -240, -180),
    (1_825_563_600, -180, -240),
];
const ST_JOHNS: [(u64, i16, i16); 4] = [
    (1_772_947_800, -210, -150),
    (1_793_507_400, -150, -210),
    (1_805_002_200, -210, -150),
    (1_825_561_800, -150, -210),
];
const ADELAIDE: [(u64, i16, i16); 4] =
    [(1_775_320_200, 630, 570), (1_791_045_000, 570, 630), (1_806_769_800, 630, 570), (1_822_494_600, 570, 630)];

/// A place by its file word.
fn at(key: &str) -> Zone {
    Zone::parse(key).unwrap()
}

/// Midnight UTC of a `YYYY-MM-DD` day.
fn day(text: &str) -> u64 {
    super::super::parse_day(text).unwrap()
}

/// Asserts each change, an hour and a second either side.
fn assert_changes(zone: Zone, changes: &Changes) {
    for (when, before, after) in changes {
        let offsets = [when - 3600, when - 1, *when, when + 1, when + 3600].map(|moment| zone.offset_at(moment));
        assert_eq!(offsets, [*before, *before, *after, *after, *after], "{zone:?} at {when}");
    }
    // Between changes the offset stays as the last one set.
    for pair in changes.windows(2) {
        let middle = u64::midpoint(pair[0].0, pair[1].0);
        assert_eq!(zone.offset_at(middle), pair[0].2, "{zone:?} between {} and {}", pair[0].0, pair[1].0);
    }
}

#[test]
fn europe_changes_at_one_utc_on_the_last_sundays_of_march_and_october() {
    assert_changes(at("berlin"), &BERLIN);
    assert_changes(at("london"), &LONDON);
    assert_changes(at("athens"), &ATHENS);
    // Paris and Madrid keep Berlin's clock.
    assert_changes(at("paris"), &BERLIN);
    assert_changes(at("madrid"), &BERLIN);
    // 2026: Berlin skips 02:00 to 03:00, then repeats 02:00.
    assert_eq!(day("2026-03-29") + 3600, BERLIN[4].0);
    assert_eq!(day("2026-10-25") + 3600, BERLIN[5].0);
    assert_eq!(day("2027-03-28") + 3600, BERLIN[6].0);
    assert_eq!(day("2027-10-31") + 3600, BERLIN[7].0);
}

#[test]
fn north_america_changes_at_two_local_standard_hours_on_the_second_sunday_of_march_and_first_of_november() {
    assert_changes(at("new_york"), &NEW_YORK);
    assert_changes(at("los_angeles"), &LOS_ANGELES);
    assert_changes(at("anchorage"), &ANCHORAGE);
    assert_changes(at("halifax"), &HALIFAX);
    assert_changes(at("st_johns"), &ST_JOHNS);
    // Chicago and Denver: 02:00 local is 08:00 and 09:00 UTC.
    let march = NEW_YORK[4].0;
    assert_eq!((at("chicago").offset_at(march + 3600 - 1), at("chicago").offset_at(march + 3600)), (-360, -300));
    assert_eq!((at("denver").offset_at(march + 7200 - 1), at("denver").offset_at(march + 7200)), (-420, -360));
    assert_eq!(day("2026-03-08") + 7 * 3600, march);
    assert_eq!(day("2026-11-01") + 6 * 3600, NEW_YORK[5].0);
    assert_eq!(day("2027-03-14") + 7 * 3600, NEW_YORK[6].0);
    assert_eq!(day("2027-11-07") + 6 * 3600, NEW_YORK[7].0);
}

#[test]
fn south_east_australia_runs_summer_time_over_new_year_from_october_to_april() {
    assert_changes(at("sydney"), &SYDNEY);
    assert_changes(at("adelaide"), &ADELAIDE);
    // Melbourne keeps Sydney's clock.
    for (when, before, after) in SYDNEY {
        assert_eq!([at("melbourne").offset_at(when - 1), at("melbourne").offset_at(when)], [before, after]);
    }
    assert_eq!(day("2026-04-04") + 16 * 3600, SYDNEY[4].0);
    assert_eq!(day("2026-10-03") + 16 * 3600, SYDNEY[5].0);
    // Summer time spans the new year.
    assert_eq!(at("sydney").offset_at(day("2027-01-01")), 660);
    assert_eq!(at("sydney").offset_at(day("2026-07-01")), 600);
}

#[test]
fn new_zealand_starts_summer_time_in_late_september() {
    assert_changes(at("auckland"), &AUCKLAND);
    assert_eq!(day("2026-04-04") + 14 * 3600, AUCKLAND[4].0);
    assert_eq!(day("2026-09-26") + 14 * 3600, AUCKLAND[5].0);
    assert_eq!(at("auckland").offset_at(day("2027-01-01")), 780);
    assert_eq!(at("auckland").offset_at(day("2026-07-01")), 720);
}

#[test]
fn a_place_without_a_rule_and_a_plain_offset_never_change() {
    let unruled = PLACES.iter().filter(|place| place.rule == Rule::None).map(|place| at(place.key));
    let offsets = OFFSETS.iter().map(|minutes| Zone::Offset(*minutes));
    for zone in unruled.chain(offsets).chain([Zone::Offset(15)]) {
        let standard = zone.offset_at(0);
        // Every 30 days for seven years.
        let moments = (0..84).map(|spell| day("2024-01-01") + spell * 30 * DAY_SECONDS);
        assert!(moments.map(|utc| zone.offset_at(utc)).all(|minutes| minutes == standard), "{zone:?}");
    }
    assert_eq!(at("tokyo").offset_at(day("2026-07-01")), 540);
    assert_eq!(Zone::Offset(-210).offset_at(day("2026-07-01")), -210);
}

#[test]
fn a_rule_holds_for_the_whole_range_of_instants() {
    // Instants near the ends of the clock's range.
    for utc in [0, 1, 946_684_800, 4_102_444_800, 253_402_300_799] {
        let london = at("london").offset_at(utc);
        let sydney = at("sydney").offset_at(utc);
        assert!([0, 60].contains(&london) && [600, 660].contains(&sydney), "{utc}");
    }
}

#[test]
fn words_name_places_and_offsets_and_read_back() {
    for (index, place) in PLACES.iter().enumerate() {
        let zone = Zone::Place(u8::try_from(index).unwrap());
        assert_eq!(Zone::parse(place.key), Some(zone));
        assert_eq!(zone.word(), place.key);
        assert_eq!(zone.place(), Some(place));
    }
    for minutes in OFFSETS.into_iter().chain([-15, 15, -705, 825]) {
        let zone = Zone::Offset(minutes);
        assert_eq!(Zone::parse(&zone.word()), Some(zone), "{minutes}");
    }
    assert_eq!(Zone::Offset(60).word(), "utc+01:00");
    assert_eq!(Zone::Offset(-210).word(), "utc-03:30");
    assert_eq!(Zone::Offset(0).word(), "utc+00:00");
    let bad = [
        "",
        "utc",
        "utc+1:00",
        "utc+01:0",
        "utc+01:07",
        "utc+15:00",
        "utc-13:00",
        "utc-00:00",
        "UTC+01:00",
        "Berlin",
        "utc+0100",
    ];
    assert!(bad.iter().all(|word| Zone::parse(word).is_none()), "{bad:?}");
}

#[test]
fn the_table_lists_each_place_once_with_a_real_offset() {
    let keys: Vec<&str> = PLACES.iter().map(|place| place.key).collect();
    for (at, key) in keys.iter().enumerate() {
        assert!(!keys[..at].contains(key), "{key} twice");
        assert!(key.bytes().all(|byte| byte.is_ascii_lowercase() || byte == b'_'), "{key}");
    }
    assert!(PLACES.iter().all(|place| is_offset(i64::from(place.standard))));
    assert!(u8::try_from(PLACES.len()).is_ok());
    assert!(PLACES.windows(2).all(|pair| pair[0].standard <= pair[1].standard), "west to east");
    // Every name is its own label.
    let names: Vec<Label> = PLACES.iter().map(|place| place.name).collect();
    assert!(names.iter().enumerate().all(|(at, name)| !names[..at].contains(name)));
    assert!(OFFSETS.iter().all(|minutes| is_offset(i64::from(*minutes))));
    assert!(OFFSETS.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!((OFFSETS[0], OFFSETS[OFFSETS.len() - 1]), (ZONE_WEST_MINUTES, ZONE_EAST_MINUTES));
    assert!([-210, 0, 330, 345, 525, 765].iter().all(|zone| OFFSETS.contains(zone)));
    assert!(is_offset(60) && is_offset(-720) && is_offset(840));
    assert!(!is_offset(61) && !is_offset(855) && !is_offset(-735));
}

#[test]
fn every_offset_of_the_old_list_stays_reachable() {
    for utc in [day("2026-01-15"), day("2026-07-15")] {
        let listed = Zone::listed(&[], utc);
        for minutes in OFFSETS {
            let plain = listed.contains(&Zone::Offset(minutes));
            let places = listed.iter().filter_map(|zone| zone.place());
            let unruled = places.into_iter().any(|place| place.rule == Rule::None && place.standard == minutes);
            assert!(plain != unruled, "{minutes} is reachable once, not by both");
        }
    }
}

#[test]
fn the_list_runs_by_the_offset_in_force_and_keeps_the_table_order_within_one() {
    let january = Zone::listed(&[], day("2026-01-15"));
    let july = Zone::listed(&[], day("2026-07-15"));
    for (zone_list, utc) in [(&january, day("2026-01-15")), (&july, day("2026-07-15"))] {
        assert!(zone_list.windows(2).all(|pair| pair[0].offset_at(utc) <= pair[1].offset_at(utc)));
    }
    let keys = |zones: &[Zone]| zones.iter().map(|zone| zone.word().into_owned()).collect::<Vec<_>>();
    let position = |zones: &[Zone], key: &str| keys(zones).iter().position(|word| word == key).unwrap();
    // Los Angeles precedes Phoenix; both read -07:00 in July.
    assert!(position(&july, "los_angeles") < position(&july, "phoenix"));
    assert_eq!(july[position(&july, "los_angeles")].offset_at(day("2026-07-15")), -420);
    // In January: Los Angeles, plain -08:00, then Phoenix.
    assert!(position(&january, "los_angeles") < position(&january, "utc-08:00"));
    assert!(position(&january, "utc-08:00") < position(&january, "phoenix"));
    // Berlin joins Lagos in January, passes it in July.
    assert_eq!(position(&january, "lagos") + 1, position(&january, "berlin"));
    assert!(position(&july, "lagos") < position(&july, "berlin"));
    assert_eq!(january.len(), july.len());
}

#[test]
fn the_list_adds_the_zone_in_use_and_the_default_once() {
    let utc = day("2026-01-15");
    let plain = Zone::listed(&[], utc);
    let odd = Zone::Offset(15);
    let with = Zone::listed(&[odd, odd, at("berlin"), Zone::Offset(60)], utc);
    assert_eq!(with.len(), plain.len() + 2);
    assert_eq!(with.iter().filter(|zone| **zone == odd).count(), 1);
    assert_eq!(with.iter().filter(|zone| **zone == at("berlin")).count(), 1);
    // The plain +01:00 returns after places at that offset.
    let at_one = with.iter().position(|zone| *zone == Zone::Offset(60)).unwrap();
    assert!(at_one > with.iter().position(|zone| *zone == at("lagos")).unwrap());
}
