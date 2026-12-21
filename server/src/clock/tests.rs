use lang::Language;

use super::*;
use crate::message::Message;
use crate::state::Note;

/// A note's values as the default language words them.
fn words(note: &Note) -> Vec<String> {
    note.words(lang::Language::DEFAULT.locale())
}

/// 26 Nov 2026 at `h:m:s`.
fn at(h: i64, minutes: i64, seconds: i64) -> i64 {
    let day = (time::parse_day("2026-11-26").unwrap() - Y2K_UNIX_SECONDS) as i64;
    (day + h * 3600 + minutes * 60 + seconds) * SECOND_MS
}

/// Sample clocks: 14:05:12, 12:05:09 and +2:00:03.
fn sample() -> Reading {
    Reading::new(at(14, 5, 12), at(12, 5, 9), None)
}

fn network() -> i64 {
    at(14, 5, 14)
}

fn clock(milliseconds: i64) -> String {
    time_of_day(milliseconds, TimeFormat::TwentyFourHour, Language::DEFAULT)
}

#[test]
fn a_reading_takes_the_stored_offset_when_the_clocks_agree() {
    assert_eq!(sample().offset, 7_203_000);
    let exact = Reading::new(at(14, 5, 12) + 400, at(12, 5, 9), Some(7_203_250));
    assert_eq!((exact.offset, exact.hardware), (7_203_250, at(12, 5, 9) + 150));
    // A stale stored offset gives way to the clocks' gap.
    let stale = Reading::new(at(14, 5, 12), at(14, 5, 12), Some(7_203_000));
    assert_eq!((stale.offset, stale.hardware), (0, at(14, 5, 12)));
    assert_eq!(sample().after(2500).system, at(14, 5, 14) + 500);
    assert_eq!(sample().after(2500).offset, sample().offset);
}

#[test]
fn setting_the_system_time_keeps_one_clock_or_the_offset() {
    let keep_hardware = plan(Action::SystemKeepHardware, sample(), Some(network())).unwrap();
    assert_eq!(offset_text(keep_hardware.after.offset), "+2:00:05");
    assert_eq!(keep_hardware.after.hardware, at(12, 5, 9));
    assert_eq!(keep_hardware.changes, [Change::UserTime(at(14, 5, 14))]);
    let keep_offset = plan(Action::SystemKeepOffset, sample(), Some(network())).unwrap();
    assert_eq!(
        (clock(keep_offset.after.hardware), clock(keep_offset.after.system)),
        ("12:05:11".into(), "14:05:14".into())
    );
    assert_eq!(keep_offset.changes, [Change::Hardware(at(12, 5, 11))]);
    assert_eq!(keep_offset.after.offset, sample().offset);
}

#[test]
fn setting_the_hardware_clock_keeps_the_system_time_or_the_offset() {
    let keep_system = plan(Action::HardwareKeepSystem, sample(), Some(network())).unwrap();
    assert_eq!(offset_text(keep_system.after.offset), "\u{2212}0:00:02");
    assert_eq!(keep_system.changes, [Change::Hardware(at(14, 5, 14)), Change::UserTime(at(14, 5, 12))]);
    let keep_offset = plan(Action::HardwareKeepOffset, sample(), Some(network())).unwrap();
    assert_eq!(clock(keep_offset.after.system), "16:05:17");
    assert_eq!(keep_offset.changes, [Change::Hardware(at(14, 5, 14))]);
}

#[test]
fn syncing_leaves_no_offset() {
    let to_system = plan(Action::SyncToSystem, sample(), None).unwrap();
    assert_eq!((to_system.after.hardware, to_system.after.offset), (at(14, 5, 12), 0));
    assert_eq!(to_system.changes, [Change::ClearOffset, Change::Hardware(at(14, 5, 12))]);
    let to_hardware = plan(Action::SyncToHardware, sample(), None).unwrap();
    assert_eq!((to_hardware.after.system, to_hardware.after.offset), (at(12, 5, 9), 0));
    assert_eq!(to_hardware.changes, [Change::UserTime(at(12, 5, 9))]);
}

#[test]
fn a_typed_offset_moves_the_system_time_only() {
    let typed = OffsetFields { is_negative: false, hours: 3, minutes: 0, seconds: 3 }.to_ms();
    let offset = plan(Action::Offset(typed), sample(), None).unwrap();
    assert_eq!((clock(offset.before.system), clock(offset.after.system)), ("14:05:12".into(), "15:05:12".into()));
    assert_eq!(offset.after.hardware, sample().hardware);
    assert_eq!(offset.changes, [Change::UserTime(at(15, 5, 12))]);
}

#[test]
fn network_actions_need_network_time() {
    let needing =
        [Action::SystemKeepHardware, Action::SystemKeepOffset, Action::HardwareKeepSystem, Action::HardwareKeepOffset];
    assert!(needing.iter().all(|action| action.needs_network() && plan(*action, sample(), None).is_none()));
    let free = [Action::SyncToSystem, Action::SyncToHardware, Action::Offset(0)];
    assert!(free.iter().all(|action| !action.needs_network() && plan(*action, sample(), None).is_some()));
}

#[test]
fn changes_made_later_carry_the_time_gone_by() {
    assert_eq!(Change::UserTime(1000).after(250), Change::UserTime(1250));
    assert_eq!(Change::Hardware(1000).after(-250), Change::Hardware(750));
    assert_eq!(Change::ClearOffset.after(250), Change::ClearOffset);
}

#[test]
fn plans_made_later_and_their_log_lines_carry_the_new_times() {
    let later = plan(Action::HardwareKeepSystem, sample(), Some(network())).unwrap().after(2000);
    assert_eq!(later.changes, [Change::Hardware(at(14, 5, 16)), Change::UserTime(at(14, 5, 14))]);
    assert_eq!((later.before.system, later.after.hardware), (at(14, 5, 14), at(14, 5, 16)));
    let note = later.note(TimeFormat::TwentyFourHour, Language::DEFAULT);
    assert_eq!(note.message, Message::ClockHardwareSet);
    assert_eq!(words(&note), ["14:05:16", "\u{2212}0:00:02"]);
    let lines = [
        (Action::SystemKeepHardware, Message::ClockSystemSet, ["14:05:14", "+2:00:05"]),
        (Action::SystemKeepOffset, Message::ClockSystemMoved, ["14:05:14", "12:05:11"]),
        (Action::HardwareKeepOffset, Message::ClockHardwareMoved, ["14:05:14", "16:05:17"]),
        (Action::Offset(10_803_000), Message::ClockOffsetSet, ["+3:00:03", "15:05:12"]),
    ];
    for (action, message, values) in lines {
        let note = plan(action, sample(), Some(network())).unwrap().note(TimeFormat::TwentyFourHour, Language::DEFAULT);
        assert_eq!((note.message, words(&note)), (message, values.map(String::from).to_vec()));
    }
    let synced = plan(Action::SyncToSystem, sample(), None).unwrap().note(TimeFormat::TwelveHour, Language::DEFAULT);
    assert_eq!((synced.message, words(&synced)), (Message::ClockSyncedSystem, vec!["2:05:12 PM".to_string()]));
    let synced =
        plan(Action::SyncToHardware, sample(), None).unwrap().note(TimeFormat::TwentyFourHour, Language::DEFAULT);
    assert_eq!((synced.message, words(&synced)), (Message::ClockSyncedHardware, vec!["12:05:09".to_string()]));
}

#[test]
fn the_hardware_clock_is_set_on_a_whole_second() {
    assert_eq!(whole_second(1500), Aligned { wait_ms: 500, at: 2000 });
    assert_eq!(whole_second(2000), Aligned { wait_ms: 0, at: 2000 });
    assert_eq!(whole_second(-300), Aligned { wait_ms: 300, at: 0 });
    assert_eq!(whole_second(at(14, 5, 14) + 1), Aligned { wait_ms: 999, at: at(14, 5, 15) });
}

#[test]
fn offsets_read_like_uptime_with_a_sign() {
    assert_eq!(offset_text(0), "+0:00:00");
    assert_eq!(offset_text(7_203_000), "+2:00:03");
    assert_eq!(offset_text(-1500), "\u{2212}0:00:02");
    assert_eq!(offset_text(499), "+0:00:00");
    assert!(is_zero(499) && is_zero(-499) && !is_zero(-500) && !is_zero(500));
    assert_eq!(hours_minutes_seconds(365 * 86_400), "8760:00:00");
}

#[test]
fn drift_says_behind_or_ahead() {
    assert_eq!(drift(2000), Drift { seconds: 2, is_behind: true });
    assert_eq!(drift(-61_400), Drift { seconds: 61, is_behind: false });
    assert_eq!(drift(400), Drift { seconds: 0, is_behind: false });
}

#[test]
fn zones_read_as_offsets_from_utc() {
    assert_eq!(zone_text(60), "UTC+01:00");
    assert_eq!(zone_text(-210), "UTC\u{2212}03:30");
    assert_eq!((zone_text(0), zone_text(ZONE_EAST_MINUTES)), ("UTC+00:00".into(), "UTC+14:00".into()));
    assert_eq!(local(0, Zone::Offset(-90)), -5_400_000);
}

#[test]
fn local_time_takes_the_offset_in_force_at_that_moment() {
    let berlin = Zone::parse("berlin").unwrap();
    let day = |date| (time::parse_day(date).unwrap() - Y2K_UNIX_SECONDS) as i64 * SECOND_MS;
    // Noon UTC in winter and in summer.
    assert_eq!(local(day("2026-01-15") + 12 * 3600 * SECOND_MS, berlin), day("2026-01-15") + 13 * 3600 * SECOND_MS);
    assert_eq!(local(day("2026-07-15") + 12 * 3600 * SECOND_MS, berlin), day("2026-07-15") + 14 * 3600 * SECOND_MS);
    // Europe's changeover at 2026-03-29 01:00 UTC.
    let change = day("2026-03-29") + 3600 * SECOND_MS;
    assert_eq!(local(change - SECOND_MS, berlin) - (change - SECOND_MS), 3600 * SECOND_MS);
    assert_eq!(local(change, berlin) - change, 7200 * SECOND_MS);
    // A plain offset ignores the date.
    assert_eq!(local(change, Zone::Offset(60)) - change, 3600 * SECOND_MS);
}

#[test]
fn a_place_is_worded_with_the_offset_in_force_and_a_plain_zone_with_its_offset() {
    let day = |date| time::parse_day(date).unwrap();
    let say = |zone, date| zone_name(zone, day(date), Language::DEFAULT);
    let berlin = Zone::parse("berlin").unwrap();
    assert_eq!(say(berlin, "2026-01-15"), "Berlin \u{b7} UTC+01:00");
    assert_eq!(say(berlin, "2026-07-15"), "Berlin \u{b7} UTC+02:00");
    assert_eq!(say(Zone::parse("new_york").unwrap(), "2026-07-15"), "New York \u{b7} UTC\u{2212}04:00");
    assert_eq!(say(Zone::parse("st_johns").unwrap(), "2026-01-15"), "St. John's \u{b7} UTC\u{2212}03:30");
    assert_eq!(say(Zone::parse("tokyo").unwrap(), "2026-07-15"), "Tokyo \u{b7} UTC+09:00");
    assert_eq!(say(Zone::Offset(-210), "2026-07-15"), "UTC\u{2212}03:30");
}

#[test]
fn the_first_zone_comes_from_the_system_time() {
    let utc = at(13, 5, 14);
    assert_eq!(guess_zone(at(14, 5, 12), utc), Zone::Offset(60));
    assert_eq!(guess_zone(utc - (5 * 3600 + 29 * 60) * SECOND_MS, utc), Zone::Offset(-330));
    assert_eq!(guess_zone(utc + 7 * 60 * SECOND_MS, utc), Zone::Offset(0));
    assert_eq!(guess_zone(utc + 8 * 60 * SECOND_MS, utc), Zone::Offset(15));
    assert_eq!(guess_zone(utc + 20 * 3600 * SECOND_MS, utc), Zone::Offset(ZONE_EAST_MINUTES));
    assert_eq!(guess_zone(utc - 20 * 3600 * SECOND_MS, utc), Zone::Offset(ZONE_WEST_MINUTES));
}

#[test]
fn times_keep_their_formats_with_seconds() {
    let moment = |date, time| moment(at(14, 5, 12), date, time, Language::DEFAULT);
    let whole = |format| time::format_date(time::parse_day("2026-11-26").unwrap(), format, Language::DEFAULT);
    let (names, numbers) = (whole(DateFormat::DayMonthNameYear), whole(DateFormat::YearMonthDay));
    assert_eq!(moment(DateFormat::DayMonthNameYear, TimeFormat::TwentyFourHour), format!("{names}, 14:05:12"));
    assert_eq!(moment(DateFormat::YearMonthDay, TimeFormat::TwelveHourSeconds), format!("{numbers}, 2:05:12 PM"));
    assert_eq!(time_of_day(at(14, 5, 12) + 999, TimeFormat::TwelveHour, Language::DEFAULT), "2:05:12 PM");
    assert_eq!(from_1900(3_155_673_600_000), 0);
    assert_eq!((unix_seconds(0), unix_seconds(i64::MIN / 2)), (946_684_800, 0));
}

#[test]
fn the_offset_editor_wraps_minutes_and_stops_hours() {
    let fields = OffsetFields::of(7_203_000);
    assert_eq!(fields, OffsetFields { is_negative: false, hours: 2, minutes: 0, seconds: 3 });
    assert_eq!(fields.to_ms(), 7_203_000);
    assert!(OffsetFields::of(-2000).is_negative && !OffsetFields::of(-400).is_negative);
    assert_eq!(OffsetFields::of(-2000).to_ms(), -2000);
    let full = OffsetFields { is_negative: false, hours: OFFSET_HOURS_MAX, minutes: 59, seconds: 59 };
    assert_eq!(OffsetFields::of(i64::MAX / 2), full);
    assert_eq!(full.step(Field::Seconds, 1).seconds, 0);
    assert_eq!(full.step(Field::Seconds, 1).minutes, 59);
    assert_eq!(fields.step(Field::Minutes, -1).minutes, 59);
    assert_eq!(fields.step(Field::Hours, -3).hours, 0);
    assert_eq!(full.step(Field::Hours, 1).hours, OFFSET_HOURS_MAX);
    assert!(fields.step(Field::Sign, -1).is_negative && !fields.step(Field::Sign, 2).is_negative);
    assert_eq!((fields.text(Field::Sign), fields.text(Field::Hours)), ("+".into(), "02".into()));
    assert_eq!(fields.step(Field::Sign, 1).text(Field::Sign), "\u{2212}");
    assert_eq!(OffsetFields { hours: 123, ..fields }.text(Field::Hours), "123");
    assert_eq!((Field::at(0), Field::at(9)), (Field::Sign, Field::Seconds));
}
