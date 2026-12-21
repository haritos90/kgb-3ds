use super::*;

const GAME: u64 = 0x0004_0000_0012_6300;
const OTHER: u64 = 0x0004_0000_0003_0600;

fn event(title: u64, kind: PlayKind, minutes: u32) -> PlayEvent {
    PlayEvent { title, kind, minutes }
}

fn tally(events: &[(u64, PlayKind, u32)]) -> HashMap<u64, Played> {
    let mut tally = Tally::default();
    events.iter().for_each(|(title, kind, minutes)| tally.add(event(*title, *kind, *minutes)));
    tally.finish()
}

fn played(found: &HashMap<u64, Played>, title: u64) -> (u32, u32, Option<u32>) {
    let played = found.get(&title).copied().unwrap_or_default();
    (played.minutes, played.launches, played.last)
}

#[test]
fn codes_name_their_events() {
    use PlayKind::{ClockSet, Exit, Launch, Leave, LidClosed, LidOpened, Other, Return, Shutdown};
    let kinds: Vec<PlayKind> = (0..=13).map(PlayKind::from_code).collect();
    let expected =
        [Launch, Exit, Other, Other, Return, Leave, Other, Other, LidClosed, LidOpened, Shutdown, ClockSet, ClockSet];
    assert_eq!(kinds[..13], expected);
    assert_eq!(PlayKind::from_code(13), Other);
    assert_eq!(PlayKind::from_code(255), Other);
}

#[test]
fn a_launch_counts_until_its_exit() {
    let found = tally(&[(GAME, PlayKind::Launch, 100), (GAME, PlayKind::Exit, 160)]);
    assert_eq!(played(&found, GAME), (60, 1, Some(160)));
}

#[test]
fn the_first_play_is_the_earliest_start() {
    use PlayKind::{Exit, Launch, Return};
    let found = tally(&[(GAME, Exit, 10), (GAME, Return, 20), (GAME, Exit, 30), (GAME, Launch, 90)]);
    assert_eq!(found[&GAME].first, Some(20));
    assert_eq!(found[&GAME].first_seconds(), Some(Y2K_UNIX_SECONDS + 20 * SECONDS_PER_MINUTE));
    assert_eq!(Played::default().first_seconds(), None);
}

#[test]
fn time_in_the_home_menu_is_not_play() {
    use PlayKind::{Exit, Launch, Leave, Return};
    let found = tally(&[(GAME, Launch, 0), (GAME, Leave, 30), (GAME, Return, 50), (GAME, Exit, 70), (GAME, Exit, 90)]);
    // Thirty, then twenty; the second exit has no start.
    assert_eq!(played(&found, GAME), (50, 1, Some(70)));
}

#[test]
fn a_closed_lid_pauses_the_count() {
    use PlayKind::{Exit, Launch, LidClosed, LidOpened};
    let events = [
        (GAME, Launch, 0),
        (0, LidClosed, 10),
        (0, LidClosed, 15),
        (0, LidOpened, 500),
        (0, LidOpened, 505),
        (GAME, Exit, 520),
    ];
    assert_eq!(played(&tally(&events), GAME), (30, 1, Some(520)));
    // Ending while the lid is shut counts what ran before.
    let shut = [(GAME, Launch, 0), (0, LidClosed, 10), (GAME, Exit, 900)];
    assert_eq!(played(&tally(&shut), GAME).0, 10);
    // Lid events alone change nothing.
    assert!(tally(&[(0, LidOpened, 5), (0, LidClosed, 9)]).is_empty());
}

#[test]
fn an_end_without_a_start_is_ignored() {
    use PlayKind::{Exit, Launch, Leave};
    assert!(tally(&[(GAME, Exit, 40), (GAME, Leave, 50)]).is_empty());
    // Another title's end leaves the open span alone.
    let found = tally(&[(GAME, Launch, 0), (OTHER, Exit, 5), (GAME, Exit, 25)]);
    assert_eq!(played(&found, GAME), (25, 1, Some(25)));
    assert_eq!(played(&found, OTHER), (0, 0, None));
}

#[test]
fn a_start_without_an_end_is_ignored() {
    use PlayKind::{ClockSet, Exit, Launch, Shutdown};
    let found = tally(&[(GAME, Launch, 0), (OTHER, Launch, 30), (OTHER, Exit, 40), (GAME, Launch, 50)]);
    assert_eq!(played(&found, GAME), (0, 2, Some(50)));
    assert_eq!(played(&found, OTHER), (10, 1, Some(40)));
    for cut in [Shutdown, ClockSet] {
        let found = tally(&[(GAME, Launch, 0), (0, cut, 10), (GAME, Exit, 20)]);
        assert_eq!(played(&found, GAME), (0, 1, Some(0)), "{cut:?}");
    }
}

#[test]
fn odd_input_never_panics() {
    use PlayKind::{Exit, Launch, LidClosed, LidOpened, Other};
    // A clock that went back leaves the span out.
    let back = tally(&[(GAME, Launch, 100), (GAME, Exit, 40)]);
    assert_eq!(played(&back, GAME), (0, 1, Some(100)));
    let lid_back = tally(&[(GAME, Launch, 100), (0, LidClosed, 50), (0, LidOpened, 60), (GAME, Exit, 70)]);
    assert_eq!(played(&lid_back, GAME).0, 0);
    let huge = tally(&[(GAME, Launch, 0), (GAME, Exit, u32::MAX), (GAME, Launch, 0), (GAME, Exit, u32::MAX)]);
    assert_eq!(played(&huge, GAME).0, u32::MAX);
    assert!(tally(&[(u64::MAX, Other, u32::MAX)]).is_empty());
}

#[test]
fn hours_minutes_and_dates_come_out_whole() {
    let played = Played { minutes: 5200, launches: 124, last: Some(0), first: Some(0), ..Played::default() };
    assert_eq!(played.hours_and_minutes(), (86, 40));
    assert_eq!(Played { minutes: 40, ..played }.hours_and_minutes(), (0, 40));
    assert_eq!(played.last_seconds(), Some(Y2K_UNIX_SECONDS));
    assert_eq!(Played::default().last_seconds(), None);
    let last = Played { last: Some(14_000_000), ..played }.last_seconds().unwrap_or_default();
    assert_eq!(
        crate::time::format_date(last, crate::time::DateFormat::YearMonthDay, lang::Language::DEFAULT),
        "2026-08-14"
    );
}

#[test]
fn the_ring_is_read_in_chunks_that_never_wrap() {
    let all: Vec<Chunk> = chunks(0, 600).collect();
    assert_eq!(all, [Chunk { at: 0, count: 256 }, Chunk { at: 256, count: 256 }, Chunk { at: 512, count: 88 }]);
    let near_end: Vec<Chunk> = chunks(72_900, 300).collect();
    assert_eq!(near_end, [Chunk { at: 72_900, count: 100 }, Chunk { at: 0, count: 200 }]);
    let full: Vec<Chunk> = chunks(40_000, 73_000).collect();
    assert_eq!(full.iter().map(|chunk| chunk.count).sum::<u32>(), HISTORY_EVENTS_MAX);
    assert!(full.iter().all(|chunk| chunk.at + chunk.count <= HISTORY_EVENTS_MAX));
    for (start, length) in [(0, 0), (-1, 10), (73_000, 10), (5, -3), (5, 73_001)] {
        assert_eq!(chunks(start, length).count(), 0, "{start} {length}");
    }
}

#[test]
fn the_reported_end_says_how_many_were_read() {
    let chunk = Chunk { at: 72_900, count: 100 };
    assert_eq!(chunk.end(), 0);
    assert_eq!(chunk.read(0), 100);
    assert_eq!(chunk.read(73_000), 100);
    assert_eq!(chunk.read(72_950), 50);
    for odd in [72_900, 1, -1, 73_001, i32::MAX] {
        assert_eq!(chunk.read(odd), 0, "{odd}");
    }
}
