use std::path::PathBuf;

use super::*;
use crate::host::HostFs;
use crate::platform::PlayKind::{self, ClockSet, Exit, Launch, Leave, LidClosed, LidOpened, Return, Shutdown};
use crate::titles::play_time::Tally;

const CORE: u64 = 0x0004_0000_0BAC_0300;
const OTHER: u64 = 0x0004_0000_0012_6300;
const GAME: &str = "/roms/nes/Star Quest.nes";
/// A jump's minute since 2000.
const AT: u32 = 14_156_640;
/// Long after every window.
const LATER: u32 = AT + 600;

fn jump(at: u32) -> Jump {
    Jump { core: CORE, at, launches: None, path: GAME.into() }
}

/// A jump to `path` noted when the history held `launches`.
fn counted(at: u32, launches: u32, path: &str) -> Jump {
    Jump { launches: Some(launches), path: path.into(), ..jump(at) }
}

/// Each jump's outcome once `events` were read.
fn outcomes(jumps: &[Jump], events: &[(u64, PlayKind, u32)], now: u32) -> Vec<Outcome> {
    let mut closer = Closer::new(jumps);
    events.iter().for_each(|(title, kind, minutes)| closer.add(event(*title, *kind, *minutes)));
    closer.finish(now).into_iter().map(|(_, outcome)| outcome).collect()
}

fn event(title: u64, kind: PlayKind, minutes: u32) -> PlayEvent {
    PlayEvent { title, kind, minutes }
}

/// A jump at `at` closed by `events` at `now`.
fn outcome(at: u32, events: &[(u64, PlayKind, u32)], now: u32) -> Outcome {
    let mut closer = Closer::new(&[jump(at)]);
    events.iter().for_each(|(title, kind, minutes)| closer.add(event(*title, *kind, *minutes)));
    closer.finish(now)[0].1
}

/// An empty card with the app's folder.
fn fresh(name: &str) -> HostFs {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/started-unit").join(name);
    std::fs::remove_dir_all(&root).ok();
    std::fs::create_dir_all(root.join("3ds/kgb")).unwrap();
    HostFs::new(&root).unwrap()
}

fn kept(fs: &HostFs) -> Option<Plays> {
    load(fs).ok()
}

fn record(path: &str, launches: u32, last: u32, minutes: u32) -> Record {
    Record { path: path.into(), launches, last, minutes }
}

#[test]
fn the_file_is_a_line_a_row_with_a_checksum_and_reads_back() {
    let racer = record("/roms/snes/Sky Racer.sfc", 3, AT - 165, 85);
    let plays = Plays { jumps: vec![jump(AT)], records: vec![racer] };
    let body =
        format!("plays\t1\njump\t000400000BAC0300\t{AT}\t{GAME}\ngame\t3\t14156475\t85\t/roms/snes/Sky Racer.sfc\n");
    let text = encode(&plays);
    assert_eq!(text, format!("{body}end\t2\t{:08x}\n", crc32fast::hash(body.as_bytes())));
    assert_eq!(decode(text.as_bytes()), Some(plays));
    assert_eq!(decode(encode(&Plays::default()).as_bytes()), Some(Plays::default()));
}

#[test]
fn a_damaged_or_cut_file_reads_as_none() {
    let bytes = encode(&Plays { jumps: vec![jump(AT)], records: vec![record(GAME, 1, AT, 9)] }).into_bytes();
    for at in [0, 3, 8, 30, bytes.len() - 3] {
        let mut damaged = bytes.clone();
        damaged[at] ^= 1;
        assert_eq!(decode(&damaged), None, "byte {at}");
    }
    assert!((0..bytes.len()).all(|cut| decode(&bytes[..cut]).is_none()));
}

#[test]
fn a_file_reads_as_its_newest_eight_jumps_and_two_hundred_records() {
    let jumps: Vec<Jump> = (0..20_000).map(|i| jump(AT + i)).collect();
    let records = (0..300).map(|i| record(&format!("/roms/nes/{i}.nes"), 1, AT + i, 1)).collect();
    let plays = decode(encode(&Plays { jumps, records }).as_bytes()).unwrap();
    assert_eq!(plays.jumps, (20_000 - 8..20_000).map(|i| jump(AT + i)).collect::<Vec<_>>());
    assert_eq!((plays.records.len(), plays.records[0].last, plays.records[199].last), (200, AT + 299, AT + 100));
}

#[test]
fn a_damaged_file_starts_empty_and_is_told_once() {
    let fs = fresh("damaged");
    card::write_whole(&fs, PLAYS_FILE, b"plays\t1\njump\t0").unwrap();
    assert_eq!(note(&fs, jump(AT)), [Note::play_record_not_read(Failure::InvalidData)]);
    assert_eq!(kept(&fs), Some(Plays { jumps: vec![jump(AT)], records: Vec::new() }));
    assert_eq!(note(&fs, jump(AT + 1)), []);
    card::write_whole(&fs, PLAYS_FILE, b"cut").unwrap();
    let told = |fs: &HostFs| close(fs, LATER, |_| Ok(())).1.notes;
    assert_eq!(told(&fs), [Note::play_record_not_read(Failure::InvalidData)]);
    assert_eq!(told(&fs), []);
}

#[test]
fn a_jump_is_noted_then_taken_back() {
    let fs = fresh("taken-back");
    assert!(note(&fs, jump(AT)).is_empty() && note(&fs, jump(AT + 3)).is_empty());
    assert_eq!(kept(&fs).map(|plays| plays.jumps), Some(vec![jump(AT), jump(AT + 3)]));
    assert!(take_back(&fs, &jump(AT + 3)).is_empty());
    assert_eq!(kept(&fs).map(|plays| plays.jumps), Some(vec![jump(AT)]));
}

#[test]
fn eight_jumps_are_kept_the_oldest_going_first() {
    assert_eq!((JUMPS_MAX, RECORDS_MAX), (8, 200));
    let fs = fresh("eight");
    (0..=JUMPS_MAX as u32).for_each(|at| assert!(note(&fs, jump(AT + at)).is_empty()));
    let jumps = kept(&fs).unwrap().jumps;
    assert_eq!((jumps.len(), &jumps[0]), (JUMPS_MAX, &jump(AT + 1)));
}

#[test]
fn two_hundred_games_are_kept_the_least_recently_played_going_first() {
    let mut plays = Plays::default();
    (0..=RECORDS_MAX as u32).for_each(|at| plays.count(&format!("/roms/nes/{at}.nes"), AT + at, 1));
    plays.trim();
    assert_eq!(plays.records.len(), RECORDS_MAX);
    assert_eq!(plays.records[0].path, format!("/roms/nes/{RECORDS_MAX}.nes"));
    assert!(find(&plays.records, "/roms/nes/0.nes").is_none() && find(&plays.records, "/roms/nes/1.nes").is_some());
}

#[test]
fn a_jump_whose_core_never_started_is_dropped() {
    // Launched in the jump's minute to four later: the jump's.
    for start in [AT, AT + 4] {
        let events = [(CORE, Launch, start), (CORE, Exit, start + 10)];
        assert_eq!(outcome(AT, &events, LATER), Outcome::Started { at: start, minutes: 10 }, "{start}");
    }
    for start in [AT - 1, AT + 5] {
        let events = [(OTHER, Exit, AT - 30), (CORE, Launch, start), (CORE, Exit, start + 10)];
        assert_eq!(outcome(AT, &events, LATER), Outcome::Dropped, "{start}");
    }
    assert_eq!(outcome(AT, &[(OTHER, Exit, AT - 30), (OTHER, Launch, AT)], LATER), Outcome::Dropped);
}

#[test]
fn a_jump_whose_start_may_still_come_waits() {
    let before = [(OTHER, Exit, AT - 30)];
    assert_eq!(
        [AT, AT + 4, AT + 5].map(|now| outcome(AT, &before, now)),
        [Outcome::Waiting, Outcome::Waiting, Outcome::Dropped]
    );
}

#[test]
fn trips_home_and_lid_closes_count_as_the_tally_counts() {
    let events = [
        (CORE, Launch, AT),
        (0, LidClosed, AT + 10),
        (0, LidOpened, AT + 50),
        (CORE, Leave, AT + 60),
        (CORE, Return, AT + 70),
        (CORE, Exit, AT + 75),
    ];
    assert_eq!(outcome(AT, &events, LATER), Outcome::Started { at: AT, minutes: 25 });
}

#[test]
fn a_shutdown_clock_set_or_other_start_ends_the_run_and_the_launch_counts() {
    for (title, kind) in [(0, Shutdown), (0, ClockSet), (OTHER, Launch), (OTHER, Return), (CORE, Launch)] {
        // Only the span closed by the trip home counts.
        let events = [
            (CORE, Launch, AT),
            (CORE, Leave, AT + 10),
            (CORE, Return, AT + 12),
            (title, kind, AT + 20),
            (CORE, Return, AT + 30),
            (CORE, Exit, AT + 40),
        ];
        assert_eq!(outcome(AT, &events, LATER), Outcome::Started { at: AT, minutes: 10 }, "{kind:?}");
    }
    assert_eq!(outcome(AT, &[(CORE, Launch, AT)], LATER), Outcome::Started { at: AT, minutes: 0 });
}

#[test]
fn a_clock_set_back_waits_for_nothing_and_never_ages_a_record() {
    assert_eq!(outcome(AT, &[(OTHER, Exit, AT - 90)], AT - 60), Outcome::Dropped);
    let backwards = [(CORE, Launch, AT), (CORE, Exit, AT - 30)];
    assert_eq!(outcome(AT, &backwards, LATER), Outcome::Started { at: AT, minutes: 0 });
    let mut plays = Plays::default();
    plays.count(GAME, AT, 10);
    plays.count(GAME, AT - 600, 5);
    assert_eq!(plays.records, [record(GAME, 2, AT, 15)]);
}

#[test]
fn a_start_before_the_jumps_minute_is_not_its_run() {
    let events = [(CORE, Launch, AT - 1), (CORE, Exit, AT - 1), (CORE, Launch, AT), (CORE, Exit, AT + 60)];
    assert_eq!(outcome(AT, &events, LATER), Outcome::Started { at: AT, minutes: 60 });
}

#[test]
fn a_launch_goes_to_the_newest_jump_waiting_for_it() {
    // The first jump never started; the second did.
    let (first, second) = (jump(AT), Jump { at: AT + 2, path: "/roms/nes/Moon Ranger.nes".into(), ..jump(AT) });
    let mut closer = Closer::new(&[first, second]);
    for (title, kind, minutes) in [(OTHER, Launch, AT + 1), (OTHER, Exit, AT + 2), (CORE, Launch, AT + 2)] {
        closer.add(event(title, kind, minutes));
    }
    closer.add(event(CORE, Exit, AT + 40));
    let outcomes: Vec<Outcome> = closer.finish(LATER).into_iter().map(|(_, outcome)| outcome).collect();
    assert_eq!(outcomes, [Outcome::Dropped, Outcome::Started { at: AT + 2, minutes: 38 }]);
}

#[test]
fn in_its_own_minute_a_jump_takes_only_a_launch_past_its_count() {
    // An earlier run; the wrong game left, the right played.
    let events = [
        (CORE, Launch, AT - 60),
        (CORE, Exit, AT - 50),
        (CORE, Launch, AT),
        (CORE, Exit, AT),
        (CORE, Launch, AT),
        (CORE, Exit, AT + 30),
    ];
    let (wrong, right) = (counted(AT, 0, "/roms/nes/A.nes"), counted(AT, 1, "/roms/nes/B.nes"));
    let started = |minutes| Outcome::Started { at: AT, minutes };
    assert_eq!(outcomes(&[wrong, right], &events, LATER), [started(0), started(30)]);
    // A retry in the same minute takes the one launch.
    let (failed, retry) = (counted(AT, 0, GAME), counted(AT, 0, GAME));
    let events = [(CORE, Launch, AT), (CORE, Exit, AT + 20)];
    assert_eq!(outcomes(&[failed, retry], &events, LATER), [Outcome::Dropped, started(20)]);
    // Later minutes count as before.
    assert_eq!(
        outcomes(&[counted(AT, 5, GAME)], &[(CORE, Launch, AT + 1)], LATER),
        [Outcome::Started { at: AT + 1, minutes: 0 }]
    );
}

#[test]
fn a_full_history_dropping_an_old_launch_of_the_core_keeps_the_jump() {
    // At the note the history still holds an old launch.
    let at_note = [(CORE, Launch, AT - 900_000), (CORE, Exit, AT - 899_990), (OTHER, Launch, AT - 10)];
    let mut tally = Tally::default();
    at_note.iter().for_each(|(title, kind, minutes)| tally.add(event(*title, *kind, *minutes)));
    let noted = tally.finish()[&CORE].launches_in(AT);
    assert_eq!(noted, 0);
    // By the close, the full ring has dropped it.
    let at_close = [(CORE, Exit, AT - 899_990), (OTHER, Launch, AT - 10), (CORE, Launch, AT), (CORE, Exit, AT + 30)];
    let started = Outcome::Started { at: AT, minutes: 30 };
    assert_eq!(outcomes(&[counted(AT, noted, "/roms/nes/A.nes")], &at_close, LATER), [started]);
}

#[test]
fn a_full_history_is_harmless_when_the_launch_is_a_minute_later() {
    let at_close = [(CORE, Launch, AT + 1), (CORE, Exit, AT + 30)];
    let started = Outcome::Started { at: AT + 1, minutes: 29 };
    assert_eq!(outcomes(&[counted(AT, 1, "/roms/nes/A.nes")], &at_close, LATER), [started]);
}

#[test]
fn the_tally_counts_the_launches_in_each_titles_latest_launch_minute() {
    let mut tally = Tally::default();
    let events =
        [(CORE, Launch, AT - 60), (CORE, Exit, AT - 50), (CORE, Launch, AT), (CORE, Exit, AT), (CORE, Launch, AT)];
    events.iter().for_each(|(title, kind, minutes)| tally.add(event(*title, *kind, *minutes)));
    let played = tally.finish()[&CORE];
    assert_eq!((played.launches, played.launches_in(AT), played.launches_in(AT - 60)), (3, 2, 0));
}

#[test]
fn two_games_started_in_one_minute_each_get_their_own_record() {
    let fs = fresh("one-minute");
    let read = |events: &'static [(u64, PlayKind, u32)]| {
        move |each: &mut dyn FnMut(PlayEvent)| {
            events.iter().for_each(|(title, kind, minutes)| each(event(*title, *kind, *minutes)));
            Ok(())
        }
    };
    assert!(note(&fs, counted(AT, 0, "/roms/nes/A.nes")).is_empty());
    let (_, closed) = close(&fs, AT, read(&[(CORE, Launch, AT), (CORE, Exit, AT)]));
    assert_eq!(closed.records, [record("/roms/nes/A.nes", 1, AT, 0)]);
    assert!(note(&fs, counted(AT, 1, "/roms/nes/B.nes")).is_empty());
    let both = &[(CORE, Launch, AT), (CORE, Exit, AT), (CORE, Launch, AT), (CORE, Exit, AT + 30)];
    let (_, closed) = close(&fs, AT + 31, read(both));
    assert_eq!(find(&closed.records, "/roms/nes/B.nes"), Some(&record("/roms/nes/B.nes", 1, AT, 30)));
}

#[test]
fn a_jump_notes_its_count_and_an_older_row_without_one_still_reads() {
    let noted = encode(&Plays { jumps: vec![counted(AT, 7, GAME)], records: Vec::new() });
    assert!(noted.contains(&format!("jump\t000400000BAC0300\t{AT}\t7\t{GAME}\n")), "{noted}");
    assert_eq!(decode(noted.as_bytes()).map(|plays| plays.jumps), Some(vec![counted(AT, 7, GAME)]));
    let body = format!("plays\t1\njump\t000400000BAC0300\t{AT}\t{GAME}\n");
    let older = format!("{body}end\t1\t{:08x}\n", crc32fast::hash(body.as_bytes()));
    assert_eq!(decode(older.as_bytes()).map(|plays| plays.jumps), Some(vec![jump(AT)]));
}

#[test]
fn the_largest_file_the_app_writes_is_under_half_its_read_limit() {
    let long = format!("/roms/nes/{}.nes", "a".repeat(511 - "sdmc:/roms/nes/.nes".len()));
    let jump = |i: u32| Jump { core: u64::MAX, at: u32::MAX - i, launches: Some(u32::MAX), path: long.clone() };
    let record = |i: u32| record(&format!("{}{i:03}", &long[..long.len() - 3]), u32::MAX, u32::MAX - i, u32::MAX);
    let jumps = (0..JUMPS_MAX as u32).map(jump).collect();
    let text = encode(&Plays { jumps, records: (0..RECORDS_MAX as u32).map(record).collect() });
    assert!((text.len() as u64) < FILE_BYTES_MAX / 2, "{}", text.len());
}

#[test]
fn a_jump_inside_its_window_waits_whatever_the_history_holds() {
    // Dated ahead, as after a clock set back; then emptied.
    assert_eq!(outcome(AT, &[(OTHER, Exit, AT + 9000), (OTHER, Launch, AT)], AT + 1), Outcome::Waiting);
    assert_eq!(outcome(AT, &[], AT + 2), Outcome::Waiting);
    assert_eq!(outcome(AT, &[(OTHER, Launch, AT + 1)], AT + 5), Outcome::Dropped);
}

#[test]
fn a_record_follows_its_path_in_any_case_and_a_renamed_file_starts_afresh() {
    let mut plays = Plays::default();
    plays.count(GAME, AT, 10);
    plays.count("/ROMS/NES/star quest.NES", AT + 60, 5);
    assert_eq!(plays.records, [record(GAME, 2, AT + 60, 15)]);
    assert_eq!(find(&plays.records, "/roms/NES/Star Quest.nes"), plays.records.first());
    assert!(find(&plays.records, "/roms/nes/Star Quest 2.nes").is_none());
    assert!(find(&plays.records, "/roms/snes/Star Quest.nes").is_none());
}

#[test]
fn closing_counts_into_the_file_and_keeps_what_was_noted_meanwhile() {
    let fs = fresh("closing");
    let never = Jump { at: AT + 200, ..jump(AT) };
    assert!(note(&fs, jump(AT)).is_empty() && note(&fs, never).is_empty());
    let meanwhile = jump(LATER - 1);
    let events = [(CORE, Launch, AT), (CORE, Exit, AT + 30), (OTHER, Launch, AT + 100)];
    let (read, closed) = close(&fs, LATER, |each| {
        events.iter().for_each(|(title, kind, minutes)| each(event(*title, *kind, *minutes)));
        assert!(note(&fs, meanwhile.clone()).is_empty());
        Ok(())
    });
    assert!(read.is_ok() && closed.notes.is_empty());
    assert_eq!(closed.records, [record(GAME, 1, AT, 30)]);
    assert_eq!(kept(&fs), Some(Plays { jumps: vec![meanwhile], records: closed.records }));
}

#[test]
fn an_unread_history_closes_nothing_and_no_file_is_made_for_nothing() {
    let fs = fresh("unread");
    assert!(close(&fs, LATER, |_| Ok(())).0.is_ok() && fs.stat(PLAYS_FILE).is_err());
    assert!(note(&fs, jump(AT)).is_empty());
    let before = kept(&fs);
    let (read, closed) = close(&fs, LATER, |each| {
        each(event(OTHER, Launch, AT + 1));
        Err(io::ErrorKind::Unsupported.into())
    });
    assert!(read.is_err() && closed.records.is_empty() && closed.notes.is_empty());
    assert_eq!(kept(&fs), before);
}

#[test]
fn a_write_stopped_between_its_renames_hides_no_record() {
    let fs = fresh("stopped");
    let older = Plays { jumps: Vec::new(), records: vec![record(GAME, 1, AT, 9)] };
    let newer = Plays { jumps: vec![jump(LATER)], ..older.clone() };
    // The file moved aside; its successor whole, not in place.
    card::write_whole(&fs, &Wrap::Aside.around(PLAYS_FILE), encode(&older).as_bytes()).unwrap();
    for part in card::part_paths(PLAYS_FILE) {
        card::write_whole(&fs, &part, encode(&newer).as_bytes()).unwrap();
        assert_eq!(kept(&fs).as_ref(), Some(&newer), "{part}");
        fs.remove_file(&part).unwrap();
    }
    assert_eq!(close(&fs, LATER, |_| Ok(())).1.records, older.records);
    assert!(note(&fs, jump(AT)).is_empty());
    assert_eq!(kept(&fs).map(|plays| plays.records), Some(older.records));
}

#[test]
fn settling_without_waiting_jumps_skips_the_history_and_replaces_a_damaged_file() {
    let fs = fresh("settle-empty");
    let mut calls = 0;
    let (read, closed) = settle(&fs, |_| {
        calls += 1;
        Ok(())
    });
    assert!(read.is_ok() && closed.records.is_empty() && closed.notes.is_empty());
    assert_eq!(calls, 0);
    assert!(fs.stat(PLAYS_FILE).is_err());
    // A kept record without waiting jumps needs no history reading.
    let kept_only = Plays { jumps: Vec::new(), records: vec![record(GAME, 1, AT, 9)] };
    card::write_whole(&fs, PLAYS_FILE, encode(&kept_only).as_bytes()).unwrap();
    let (read, closed) = settle(&fs, |_| {
        calls += 1;
        Ok(())
    });
    assert!(read.is_ok() && closed.notes.is_empty() && closed.records == kept_only.records);
    assert_eq!(calls, 0);
    // A damaged file is replaced and told without reading history.
    card::write_whole(&fs, PLAYS_FILE, b"cut").unwrap();
    let (read, closed) = settle(&fs, |_| {
        calls += 1;
        Ok(())
    });
    assert!(read.is_ok() && closed.records.is_empty());
    assert_eq!(closed.notes, [Note::play_record_not_read(Failure::InvalidData)]);
    assert_eq!((calls, kept(&fs)), (0, Some(Plays::default())));
    let (read, closed) = settle(&fs, |_| {
        calls += 1;
        Ok(())
    });
    assert!(read.is_ok() && closed.notes.is_empty() && calls == 0);
}

#[test]
fn settling_counts_a_started_jump_and_drops_one_that_never_started() {
    let fs = fresh("settle-started");
    assert!(note(&fs, counted(AT, 0, "/roms/nes/A.nes")).is_empty());
    assert!(note(&fs, counted(AT + 11, 0, "/roms/nes/B.nes")).is_empty());
    let before_alone = [(CORE, Launch, AT), (CORE, Exit, AT + 10)];
    let (read, closed) = settle(&fs, |each| {
        before_alone.iter().for_each(|(title, kind, minutes)| each(event(*title, *kind, *minutes)));
        Ok(())
    });
    assert!(read.is_ok() && closed.notes.is_empty());
    let expected = [record("/roms/nes/A.nes", 1, AT, 10)];
    assert_eq!(closed.records, expected);
    assert_eq!(kept(&fs), Some(Plays { jumps: Vec::new(), records: closed.records }));
    let later = [before_alone.as_slice(), &[(CORE, Launch, AT + 12), (CORE, Exit, AT + 42)]].concat();
    let (read, after) = close(&fs, AT + 60, |each| {
        later.iter().for_each(|(title, kind, minutes)| each(event(*title, *kind, *minutes)));
        Ok(())
    });
    assert!(read.is_ok() && after.records == expected);
}
