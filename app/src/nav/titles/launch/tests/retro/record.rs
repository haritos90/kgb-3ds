//! What the cores played of the games KGB started.

use std::time::{Duration, Instant};

use server::lock::LockExt;
use server::platform::PlayKind::{Exit, Launch};
use server::platform::{Media, PlayEvent, PlayKind, Power};
use server::storage::PLAYS_FILE;
use server::time;
use server::titles::play_time::{self, Played};
use server::titles::started::{self, Jump, Record};
use ui::Label;
use ui::model::{Bottom, FactRow, Key, Tab, Top, Touch};
use ui::screens::TITLE_LIST_ROWS;

use super::{FCEUMM, GAME, RETRO_CHIP, installed, launch, on_game, put};
use crate::language;
use crate::nav::files::actions::Action;
use crate::nav::tests::{choose, confirm, on};
use crate::nav::titles::launch::tests::{menu, pick, refused};
use crate::tests::{Bench, answered};
use crate::whole::FsExt;

/// A jump's minute since 2000, long past.
const AT: u32 = 14_156_640;
const OTHER_GAME: &str = "/roms/nes/Moon Base.nes";
const HEADING: &str = "Started from KGB";

/// The jumps the play file notes, as its lines.
fn jumps(bench: &Bench) -> Vec<String> {
    let text = bench.app.sd.read_all(PLAYS_FILE).map_or_default(|bytes| String::from_utf8(bytes).unwrap());
    text.lines().filter(|line| line.starts_with("jump\t")).map(String::from).collect()
}

fn line(at: u32, game: &str) -> String {
    format!("jump\t{FCEUMM:016X}\t{at}\t{game}")
}

fn event(kind: PlayKind, minutes: u32) -> PlayEvent {
    PlayEvent { title: FCEUMM, kind, minutes }
}

/// Two games, a jump and `history`, before any frame.
fn before_start(name: &str, history: Option<Vec<PlayEvent>>) -> Bench {
    noted_at(name, AT, None, history)
}

/// As `before_start`, the jump at `at` with `launches` noted.
fn noted_at(name: &str, at: u32, launches: Option<u32>, history: Option<Vec<PlayEvent>>) -> Bench {
    let bench = Bench::new(name, Some(&answered()));
    let sd = bench.app.sd.as_ref();
    put(sd, GAME, b"NES\x1a");
    put(sd, OTHER_GAME, b"NES\x1a");
    assert!(started::note(sd, Jump { core: FCEUMM, at, launches, path: GAME.into() }).is_empty());
    *bench.fake.plays.locked() = history;
    bench
}

/// The older systems' games listed in Titles.
fn listed(bench: &mut Bench) {
    bench.tap(Touch::Tab(Tab::Home));
    installed(bench, &[FCEUMM], Media::Sd);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.tap(Touch::Filter(RETRO_CHIP));
    bench.screens();
}

/// The game `name`'s Details, every row as label and value.
fn details(bench: &mut Bench, name: &str) -> Vec<(String, String)> {
    pick(bench, name);
    bench.press(Key::A);
    assert_eq!(menu(bench)[3].0, language::string(Label::TitleProperties));
    bench.tap(Touch::Row(3));
    let mut rows = Vec::new();
    loop {
        let (top, _) = bench.screens();
        let Top::Properties(page) = top.body else { panic!("not Details") };
        let known = rows.len();
        let shown = page.rows.rows.iter().enumerate().filter(|(at, _)| page.rows.first + at >= known);
        rows.extend(shown.map(|(_, row)| match row {
            FactRow::Heading(heading) => (heading.clone(), String::new()),
            FactRow::Fact { label, value, .. } => (label.clone(), value.clone()),
            FactRow::Line(text) | FactRow::Note(text) => (String::new(), text.clone()),
        }));
        if rows.len() >= page.rows.total {
            // Back through the menu to the card.
            for _ in 0..3 {
                if matches!(bench.screens().1.body, Bottom::TitlePanel(_)) {
                    break;
                }
                bench.press(Key::B);
            }
            return rows;
        }
        bench.press(Key::Down);
    }
}

/// The group a record shows: play time, launches, last start.
fn group(bench: &Bench, time: &str, launches: &str, last: u32) -> Vec<(String, String)> {
    let played = Played { last: Some(last), ..Played::default() };
    let day = language::date(played.last_seconds().unwrap(), bench.app.state.settings().date);
    let pair = |label: &str, value: &str| (label.to_string(), value.to_string());
    vec![pair(HEADING, ""), pair("Play time", time), pair("Launches", launches), pair("Last", &day)]
}

/// Launch RetroArch confirmed on the first game: noting nothing.
fn start_alone(bench: &mut Bench) {
    pick(bench, "Star Quest");
    bench.press(Key::A);
    bench.tap(Touch::Row(1));
    confirm(bench);
    assert_eq!(*bench.fake.host.power.locked(), [Power::Launch(FCEUMM, Media::Sd)]);
}

/// The records once the next start reads `history` at `now`.
fn read_at(bench: &Bench, now: u32, history: &[PlayEvent]) -> Vec<Record> {
    let (read, closed) = started::close(bench.app.sd.as_ref(), now, |each| {
        history.iter().copied().for_each(each);
        Ok(())
    });
    assert!(read.is_ok());
    closed.records
}

#[test]
fn titles_and_files_note_the_jump_and_a_refused_one_is_taken_back() {
    let before = play_time::minutes_of(time::now());
    let mut titles = on_game("record-titles", GAME, &[FCEUMM]);
    launch(&mut titles);
    assert!(jumps(&titles).is_empty(), "nothing is noted before the answer");
    confirm(&mut titles);
    let mut files = on("record-files", Tab::Home);
    put(files.app.sd.as_ref(), "/Star Quest.nes", b"NES\x1a");
    installed(&files, &[FCEUMM], Media::Sd);
    files.tap(Touch::Tab(Tab::Files));
    files.screens();
    choose(&mut files, "Star Quest.nes", Action::Open);
    confirm(&mut files);
    let after = play_time::minutes_of(time::now());
    for (bench, game) in [(&titles, GAME), (&files, "/Star Quest.nes")] {
        let noted = jumps(bench);
        let at: u32 = noted[0].split('\t').nth(2).unwrap().parse().unwrap();
        assert!((before..=after).contains(&at), "{at}");
        assert_eq!(noted, [line(at, game)]);
    }
    let mut taken = on_game("record-refused", GAME, &[FCEUMM]);
    launch(&mut taken);
    taken.fake.host.power.locked().push(Power::Off);
    confirm(&mut taken);
    assert!(jumps(&taken).is_empty() && taken.app.sd.stat(PLAYS_FILE).is_ok());
    let mut gone = on_game("record-gone", GAME, &[FCEUMM]);
    gone.app.sd.remove_file(GAME).unwrap();
    launch(&mut gone);
    refused(&mut gone);
    assert!(gone.app.sd.stat(PLAYS_FILE).is_err(), "a refusal writes nothing");
}

#[test]
fn a_jump_notes_the_launches_of_its_core_the_history_held() {
    let bench = Bench::new("record-counted", Some(&answered()));
    put(bench.app.sd.as_ref(), GAME, b"NES\x1a");
    // Two launches in this minute, one long before.
    let now = play_time::minutes_of(time::now());
    let history = [event(Launch, AT), event(Exit, AT + 5), event(Launch, now), event(Exit, now), event(Launch, now)];
    *bench.fake.plays.locked() = Some(history.to_vec());
    let mut bench = bench;
    listed(&mut bench);
    let until = Instant::now() + Duration::from_secs(10);
    while bench.nav.titles.core_launches(FCEUMM, now).is_none() && Instant::now() < until {
        bench.screens();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(bench.nav.titles.core_launches(FCEUMM, now), Some(2));
    pick(&mut bench, "Star Quest");
    launch(&mut bench);
    confirm(&mut bench);
    let noted = jumps(&bench);
    let at: u32 = noted[0].split('\t').nth(2).unwrap().parse().unwrap();
    // A minute begun since holds no launch yet.
    let count = if at == now { 2 } else { 0 };
    assert_eq!(noted, [format!("jump\t{FCEUMM:016X}\t{at}\t{count}\t{GAME}")]);
}

#[test]
fn details_show_what_the_core_played_once_the_next_start_reads_the_history() {
    // The core started again from the HOME Menu adds nothing.
    let history = vec![event(Launch, AT), event(Exit, AT + 85), event(Launch, AT + 500), event(Exit, AT + 600)];
    let mut bench = before_start("record-details", Some(history));
    listed(&mut bench);
    let rows = details(&mut bench, "Star Quest");
    assert_eq!(rows[rows.len() - 4..], group(&bench, "1h 25m", "1", AT));
    assert!(jumps(&bench).is_empty(), "the jump is closed");
    let rows = details(&mut bench, "Moon Base");
    assert!(rows.iter().all(|(label, _)| label != HEADING), "no record, no group: {rows:?}");
}

#[test]
fn an_unread_history_keeps_the_jump_and_shows_the_record_so_far() {
    let mut bench = before_start("record-unread", None);
    let sd = bench.app.sd.as_ref();
    let earlier = [event(Launch, AT), event(Exit, AT + 85)];
    let (read, closed) = started::close(sd, AT + 600, |each| {
        earlier.iter().copied().for_each(each);
        Ok(())
    });
    assert!(read.is_ok() && closed.records.len() == 1);
    assert!(started::note(sd, Jump { core: FCEUMM, at: AT + 1000, launches: None, path: GAME.into() }).is_empty());
    listed(&mut bench);
    let rows = details(&mut bench, "Star Quest");
    assert_eq!(rows[rows.len() - 4..], group(&bench, "1h 25m", "1", AT));
    assert_eq!(jumps(&bench), [line(AT + 1000, GAME)]);
}

#[test]
fn a_start_alone_after_the_jump_closed_leaves_the_games_record() {
    let history = vec![event(Launch, AT), event(Exit, AT + 85)];
    let mut bench = before_start("record-alone-after", Some(history.clone()));
    listed(&mut bench);
    let rows = details(&mut bench, "Star Quest");
    assert_eq!(rows[rows.len() - 4..], group(&bench, "1h 25m", "1", AT));
    start_alone(&mut bench);
    assert!(jumps(&bench).is_empty(), "no jump noted");
    // RetroArch alone, five minutes later, for an hour.
    let after = [history, vec![event(Launch, AT + 90), event(Exit, AT + 150)]].concat();
    let record = Record { path: GAME.into(), launches: 1, last: AT, minutes: 85 };
    assert_eq!(read_at(&bench, AT + 200, &after), [record]);
}

#[test]
fn a_start_alone_in_the_jumps_minute_after_its_launch_counts_nothing() {
    // The game quit at once; RetroArch alone ran 30 minutes.
    let game = vec![event(Launch, AT), event(Exit, AT)];
    let whole = [game.clone(), vec![event(Launch, AT), event(Exit, AT + 30)]].concat();
    let record = Record { path: GAME.into(), launches: 1, last: AT, minutes: 0 };
    let mut bench = noted_at("record-alone-same-minute", AT, Some(0), Some(game));
    listed(&mut bench);
    start_alone(&mut bench);
    assert!(jumps(&bench).is_empty());
    assert_eq!(read_at(&bench, AT + 60, &whole), std::slice::from_ref(&record));
    // Read only once both ran, the jump takes the first.
    let unread = noted_at("record-alone-same-minute-unread", AT, Some(0), None);
    assert_eq!(read_at(&unread, AT + 60, &whole), [record]);
}

#[test]
fn a_start_alone_drops_a_jump_whose_game_never_started() {
    let now = play_time::minutes_of(time::now());
    let mut bench = noted_at("record-alone-waiting", now - 1, Some(0), Some(Vec::new()));
    listed(&mut bench);
    assert_eq!(jumps(&bench).len(), 1, "still waiting");
    start_alone(&mut bench);
    assert!(jumps(&bench).is_empty(), "dropped");
    // The next start reads RetroArch's launch: no game gets it.
    let history = [event(Launch, now), event(Exit, now + 38)];
    assert_eq!(read_at(&bench, now + 60, &history), Vec::<Record>::new());
}

#[test]
fn launching_a_cores_own_title_drops_a_waiting_jump() {
    let now = play_time::minutes_of(time::now());
    let mut bench = noted_at("record-core-title-waiting", now - 1, Some(0), Some(Vec::new()));
    bench.tap(Touch::Tab(Tab::Home));
    installed(&bench, &[FCEUMM], Media::Sd);
    bench.tap(Touch::Tab(Tab::Titles));
    bench.screens();
    let is_core = |row: &server::titles::rows::Row| matches!(row, server::titles::rows::Row::Title { family, .. } if family.base.as_ref().is_some_and(|title| title.id == FCEUMM));
    let core = bench.nav.titles.shown.iter().position(is_core).expect("core title listed");
    let total = bench.nav.titles.shown.len();
    bench.nav.titles.title.jump(core, total, TITLE_LIST_ROWS);
    assert_eq!(jumps(&bench).len(), 1, "still waiting");
    bench.press(Key::A);
    bench.tap(Touch::Row(0));
    confirm(&mut bench);
    assert_eq!(*bench.fake.host.power.locked(), [Power::Launch(FCEUMM, Media::Sd)]);
    assert!(jumps(&bench).is_empty(), "dropped before direct launch");
    let history = [event(Launch, now), event(Exit, now + 38)];
    assert_eq!(read_at(&bench, now + 60, &history), Vec::<Record>::new());
}
