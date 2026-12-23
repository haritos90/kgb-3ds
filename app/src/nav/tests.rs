mod monitor_ram;
pub(super) mod presses;
mod readings;
mod resume;
mod rollover;
pub(in crate::nav) mod shoulders;
mod sizes;
mod strips;
mod update;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use server::config::registry::{HEADINGS, LIST};
use server::config::{Filter, Settings};
use server::state::{Job, JobEnd, Kind, Reach, Subject};
use ui::model::{Bottom, JobLine, Key, Prompt, Serve, Tab, Tone, Top, Touch, WebAccess};
use ui::slide::{Toward, Turn};

use crate::buttons::Buttons;
use crate::language;
use crate::nav::code::tests::{pinned, serving};
use crate::nav::files::actions::{Action, position};
use crate::nav::home::clock;
use crate::nav::{Flow, Keys};
use crate::note::Note;
use crate::period::CONFIRM_GUARD;
use crate::remote::Source;
use crate::tests::{Bench, answered};
use crate::whole::FsExt;

/// A start that asks nothing, on `tab`, chosen by touch.
pub(super) fn on(name: &str, tab: Tab) -> Bench {
    let mut bench = Bench::new(name, Some(&answered()));
    bench.tap(Touch::Tab(tab));
    assert_eq!(bench.nav.tab, tab);
    bench
}

/// The Files tab on a card holding `files`, listed.
pub(super) fn files(name: &str, files: &[&str]) -> Bench {
    let mut bench = on(name, Tab::Home);
    files.iter().for_each(|file| bench.app.sd.write_all(&format!("/{file}"), b"data").unwrap());
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    bench
}

/// The names the Files list shows.
pub(super) fn listed(bench: &mut Bench) -> Vec<String> {
    let (top, _) = bench.screens();
    let Top::Files(list) = top.body else { panic!("not the file list") };
    list.rows.rows.iter().map(|row| row.name.clone()).collect()
}

/// The name at the Files cursor.
pub(super) fn at_cursor(bench: &mut Bench) -> String {
    let (top, _) = bench.screens();
    let Top::Files(list) = top.body else { panic!("not the file list") };
    list.rows.cursor.map(|at| list.rows.rows[at].name.clone()).expect("a cursor")
}

/// Puts the Files cursor on `name`.
pub(super) fn select(bench: &mut Bench, name: &str) {
    while at_cursor(bench) != name {
        bench.press(Key::Down);
    }
}

/// Chooses `action` on Options for the item `name`.
pub(super) fn choose(bench: &mut Bench, name: &str, action: Action) -> Flow {
    select(bench, name);
    bench.press(Key::X);
    bench.tap(Touch::Row(position(action)))
}

/// Presses `key` once the open prompt's guard is over.
pub(crate) fn answer(bench: &mut Bench, key: Key) -> Flow {
    bench.nav.ask_since = Instant::now().checked_sub(CONFIRM_GUARD).unwrap();
    bench.press(key)
}

/// Fills the card; the undo space holds nothing to drop.
pub(super) fn fill_card(bench: &mut Bench) {
    bench.view.status.sd = Some(server::platform::Space { free: 0, total: 1 << 30 });
    bench.app.state.set_undo_snapshot(Vec::new());
}

/// Confirms the open prompt once its guard is over.
pub(super) fn confirm(bench: &mut Bench) -> Flow {
    answer(bench, Key::Y)
}

/// The prompt on the touch screen.
pub(super) fn prompt(bench: &mut Bench) -> Prompt {
    let (_, bottom) = bench.screens();
    bottom.prompt.as_deref().cloned().expect("a prompt")
}

/// A prompt's title, name and lines.
pub(super) fn words(prompt: &Prompt) -> (String, String, Vec<String>) {
    let lines = prompt.lines.iter().map(|line| line.text.clone()).collect();
    (prompt.title.clone(), prompt.name.clone(), lines)
}

/// First listed row, shift, and cursor's place among the listed.
pub(super) fn scrolled(bottom: &Bottom) -> (usize, i32, usize) {
    let Bottom::Menu(menu) = bottom else { panic!("not a menu") };
    (menu.rows.first, menu.shift, menu.rows.cursor.expect("a cursor"))
}

/// The job the Activity cursor is on, by name.
fn selected_job(bench: &mut Bench) -> (usize, String) {
    let (top, _) = bench.screens();
    let Top::Jobs(list) = top.body else { panic!("not the job list") };
    let at = list.rows.cursor.expect("a cursor");
    match &list.rows.rows[at] {
        JobLine::Job(row) => (list.rows.first + at, row.name.clone()),
        JobLine::Section { .. } => panic!("the cursor is on a heading"),
    }
}

/// The Settings row under the cursor, in the whole list.
fn setting_row(bench: &mut Bench) -> usize {
    let (_, bottom) = bench.screens();
    let Bottom::Menu(menu) = bottom.body else { panic!("not a menu") };
    menu.rows.first + menu.rows.cursor.expect("a cursor")
}

#[test]
fn the_system_tab_keeps_its_page_across_tabs() {
    let mut bench = on("system-page", Tab::System);
    assert!(bench.nav.system.is_at_menu());
    // Updates is the menu's first row.
    bench.press(Key::A);
    assert!(!bench.nav.system.is_at_menu());
    bench.press(Key::R);
    assert_ne!(bench.nav.tab, Tab::System);
    bench.press(Key::L);
    assert_eq!(bench.nav.tab, Tab::System);
    assert!(!bench.nav.system.is_at_menu(), "the page stays open");
    bench.tap(Touch::Tab(Tab::System));
    assert!(bench.nav.system.is_at_menu(), "chosen again, it goes back to its menu");
}

#[test]
fn a_change_of_tab_slides_the_keys_way_or_toward_the_touched_tab() {
    let mut bench = on("tab-turns", Tab::System);
    let toward = |bench: &mut Bench| bench.nav.take_turn().and_then(Turn::toward);
    assert_eq!(toward(&mut bench), Some(Toward::Right));
    // From the last tab, R wraps round to Home.
    bench.press(Key::R);
    assert_eq!((bench.nav.tab, toward(&mut bench)), (Tab::Home, Some(Toward::Right)));
    bench.press(Key::L);
    assert_eq!((bench.nav.tab, toward(&mut bench)), (Tab::System, Some(Toward::Left)));
    bench.tap(Touch::Tab(Tab::Activity));
    assert_eq!(toward(&mut bench), Some(Toward::Left));
    bench.tap(Touch::Tab(Tab::Activity));
    assert_eq!(bench.nav.take_turn(), None, "the open tab stays");
}

#[test]
fn the_reader_resizes_with_l_and_r_and_keeps_the_size() {
    let mut bench = on("reader-size", Tab::System);
    // Updates, Settings, Log, then the release notes.
    bench.press(Key::Down);
    bench.press(Key::Down);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert!(bench.nav.notes.is_some());
    let start = bench.app.state.settings().reader;
    bench.press(Key::R);
    assert!(bench.nav.tab == Tab::System && bench.nav.notes.is_some(), "R resizes, not turns");
    let larger = bench.app.state.settings().reader;
    assert_ne!(larger, start, "the new size is kept");
    bench.press(Key::L);
    assert_eq!(bench.app.state.settings().reader, start);
    bench.press(Key::B);
    assert!(bench.nav.notes.is_none());
}

#[test]
fn any_face_button_closes_the_release_notes() {
    for key in [Key::A, Key::B, Key::X, Key::Y] {
        let mut bench = on("notes-close", Tab::System);
        // Updates, Settings, Log, then the release notes.
        bench.press(Key::Down);
        bench.press(Key::Down);
        bench.press(Key::Down);
        bench.press(Key::A);
        assert!(bench.nav.notes.is_some());
        bench.press(key);
        assert!(bench.nav.notes.is_none(), "{key:?} closes the notes");
    }
}

#[test]
fn updated_notes_stay_while_the_server_answers_until_a_face_button_closes_them() {
    let settings = Settings { is_pin_enabled: false, ..pinned() };
    let (mut bench, _) = serving("notes-serving", &settings);
    bench.nav.updated("0.34.9", &bench.app.state.settings());
    assert!(matches!(bench.screens().0.body, Top::Reader(_)));
    let port = bench.app.server.as_ref().expect("a listening server").port();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(b"GET /:api/info HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).unwrap();
    assert!(line.starts_with("HTTP/1.1 200 "), "{line}");
    assert!(bench.nav.notes.is_some(), "the request leaves the notes open");
    std::thread::sleep(Duration::from_secs(3));
    assert!(matches!(bench.screens().0.body, Top::Reader(_)), "still shown after the old countdown");
    assert!(bench.nav.notes.is_some());
    bench.press(Key::A);
    assert!(bench.nav.notes.is_none(), "a console face button closes the notes");
    let (mut bench, _) = serving("notes-serving-page", &Settings { is_pin_enabled: false, ..pinned() });
    bench.nav.updated("0.34.9", &bench.app.state.settings());
    let bit = Buttons::from(Key::B);
    let keys = Keys::new(bit, bit, bit, (Buttons::empty(), 0), None).by(Source::Page);
    assert!(matches!(bench.keys(&keys), Flow::Stay));
    assert!(bench.nav.notes.is_none(), "a page face button closes the notes");
}

#[test]
fn the_activity_cursor_follows_its_job_between_sections() {
    let mut bench = on("activity-follow", Tab::Activity);
    let state = bench.app.state.clone();
    let first = state.begin(Job::new(Kind::Upload, Subject::Name("first.cia".into())), 1, Reach::Anywhere);
    let second = state.begin(Job::new(Kind::Upload, Subject::Name("second.cia".into())), 1, Reach::Anywhere);
    let (at_first, name_first) = selected_job(&mut bench);
    bench.press(Key::Down);
    let (at, name) = selected_job(&mut bench);
    assert!(at == at_first + 1 && name != name_first);
    first.end(JobEnd::Done);
    let (now_at, now_name) = selected_job(&mut bench);
    assert_eq!(now_name, name, "the cursor stays on its job");
    assert_ne!(now_at, at, "which moved to another line");
    drop(second);
}

#[test]
fn left_and_right_page_the_activity_list_and_skip_headings() {
    let mut bench = on("activity-page", Tab::Activity);
    let state = bench.app.state.clone();
    let job = |name: String| Job::new(Kind::Upload, Subject::Name(name));
    // Lines: heading, six running, heading, eight queued.
    let running: Vec<_> = (0..6).map(|i| state.begin(job(format!("run{i}.cia")), 1, Reach::Anywhere)).collect();
    let queued: Vec<_> = (0..8).map(|i| state.queue(job(format!("wait{i}.cia")), Reach::Anywhere)).collect();
    let mut lines = Vec::new();
    for key in [Key::Right, Key::Right, Key::Right, Key::Left, Key::Left, Key::Left] {
        bench.press(key);
        lines.push(selected_job(&mut bench).0);
    }
    // Landing on the queued heading, line 7, takes line 8.
    assert_eq!(lines, [8, 14, 15, 9, 3, 1], "pages stop at the ends");
    bench.press(Key::Down);
    assert_eq!(selected_job(&mut bench).0, 2, "the cursor steps on from where the page left it");
    drop((running, queued));
}

#[test]
fn the_titles_filter_row_turns_by_key_and_by_chip_and_is_kept() {
    let mut bench = on("titles-filter", Tab::Titles);
    assert_eq!(bench.nav.titles.view().filter, Filter::All);
    bench.press(Key::Right);
    assert_eq!(bench.nav.titles.view().filter, Filter::ALL[1]);
    bench.press(Key::Left);
    bench.press(Key::Left);
    assert_eq!(bench.nav.titles.view().filter, Filter::ALL[Filter::ALL.len() - 1], "Left wraps round");
    bench.tap(Touch::Filter(3));
    assert_eq!(bench.nav.titles.view().filter, Filter::ALL[3]);
    bench.tap(Touch::Tab(Tab::Home));
    assert_eq!(bench.app.state.settings().titles.filter, Filter::ALL[3], "leaving keeps the filter");
}

#[test]
fn the_settings_cursor_steps_over_headings_by_key_and_wraps() {
    let mut bench = on("settings-headings", Tab::System);
    bench.press(Key::Down);
    bench.press(Key::A);
    let first = setting_row(&mut bench);
    assert!(!HEADINGS.contains(&first));
    let mut seen = vec![first];
    loop {
        bench.press(Key::Down);
        let row = setting_row(&mut bench);
        assert!(!HEADINGS.contains(&row), "row {row} is a heading");
        if row == first {
            break;
        }
        seen.push(row);
    }
    assert_eq!(seen.len(), LIST.len() - HEADINGS.len(), "every setting once, then round");
    bench.press(Key::Up);
    assert_eq!(setting_row(&mut bench), *seen.last().unwrap(), "Up from the first wraps to the last");
}

#[test]
fn select_marks_the_item_and_keeps_the_cursor_on_it() {
    let mut bench = files("select-stays", &["alpha.txt", "beta.txt", "gamma.txt"]);
    for name in ["beta.txt", "gamma.txt"] {
        select(&mut bench, name);
        bench.press(Key::Select);
        assert_eq!(at_cursor(&mut bench), name, "SELECT leaves the cursor where it was");
    }
}

#[test]
fn only_the_wait_for_wifi_is_a_warning_on_home() {
    let mut bench = on("home-wifi-wait", Tab::Home);
    let mut state = |note: Note| {
        bench.view.status.note = note;
        let (Top::Home(top), Bottom::Home(bottom)) = (bench.screens().0.body, bench.screens().1.body) else {
            panic!("not Home")
        };
        (top.serve, bottom.detail_tone)
    };
    assert_eq!(state(Note::WaitingForWifi), (Serve::Waiting, Tone::Warn));
    assert_eq!(state(Note::Stopped), (Serve::Off, Tone::Muted));
    assert_eq!(state(Note::NoRandom), (Serve::Off, Tone::Muted));
}

#[test]
fn home_shows_the_pin_beside_its_time_left_and_the_bar_warns_without_one() {
    let mut bench = on("home-pin-clock", Tab::Home);
    let (top, _) = bench.screens();
    let Top::Home(home) = top.body else { panic!("not Home") };
    let left = home.clock.map(|clock| (clock.left, clock.period));
    assert!(home.pin.is_some() && left.is_some_and(|(left, period)| (1..=30).contains(&left) && period == 30));
    assert_eq!(top.status.web, WebAccess::Pin);
    let mut off = Bench::new("home-pin-off", Some(&Settings { is_pin_enabled: false, ..answered() }));
    let (top, _) = off.screens();
    let Top::Home(home) = top.body else { panic!("not Home") };
    assert!(home.pin.is_none() && home.clock.is_none() && top.status.web == WebAccess::Open);
    // Part seconds count whole: 4.2 s left shows 5.
    let lefts = [4_200, 5_000, 29_001].map(|millis| clock(Duration::from_millis(millis)).left);
    assert_eq!(lefts, [5, 5, 30]);
}

/// Home as the next frame builds it.
fn home(bench: &mut Bench) -> ui::model::Home {
    let (top, _) = bench.screens();
    let Top::Home(home) = top.body else { panic!("not Home") };
    home
}

#[test]
fn dark_screens_draw_no_pin_and_a_page_still_sees_the_last_one_covered() {
    let mut bench = on("home-pin-dark", Tab::Home);
    bench.app.state.show_screens(false);
    let none = home(&mut bench);
    assert_eq!((none.pin.as_deref(), none.clock), (Some(language::UNKNOWN), None));
    bench.app.state.show_screens(true);
    let lit = home(&mut bench);
    assert!(lit.pin.as_ref().is_some_and(|pin| pin.len() == 6) && lit.clock.is_some());
    bench.app.state.show_screens(false);
    let dark = home(&mut bench);
    assert!(dark.pin == lit.pin && dark.clock.is_some());
}

#[test]
fn a_failed_random_source_shows_no_digits_and_no_pin_off() {
    let mut bench = on("home-pin-no-random", Tab::Home);
    bench.fake.is_secret_gone.store(true, std::sync::atomic::Ordering::Relaxed);
    let failed = home(&mut bench);
    assert_eq!((failed.pin.as_deref(), failed.clock), (Some(language::UNKNOWN), None));
}

#[test]
fn leaving_now_closes_before_it_cancels_the_work() {
    for leave in server::state::Leave::ALL {
        let mut bench = on("leave-now", Tab::Home);
        bench.nav.ask = Some(crate::nav::confirm::Ask::Hold { leave, jobs: Vec::new(), active: 0 });
        answer(&mut bench, Key::X);
        assert!(bench.app.state.is_closing(), "{leave:?}");
    }
}

#[test]
fn a_second_action_waits_for_the_guard() {
    use crate::nav::confirm::Ask;

    let mut bench = on("guard-second", Tab::Home);
    bench.nav.open(Ask::Hold { leave: server::state::Leave::Exit, jobs: Vec::new(), active: 0 });
    bench.press(Key::X);
    assert!(bench.nav.ask.is_some() && !bench.app.state.is_closing(), "left at once");
}

#[test]
fn a_cancel_that_does_something_waits_for_the_guard() {
    use crate::nav::confirm::Ask;
    use crate::nav::files::prompts::Blocked;

    let mut bench = on("guard-cancel", Tab::Home);
    let ask = || Ask::BlockedThen { name: String::new(), why: Blocked::Unreadable, then: Box::new(Ask::CancelAll) };
    bench.nav.open(ask());
    bench.press(Key::B);
    assert!(matches!(bench.nav.ask, Some(Ask::BlockedThen { .. })), "the press that opened it went on");
    answer(&mut bench, Key::B);
    assert!(matches!(bench.nav.ask, Some(Ask::CancelAll)), "its next question");
    bench.press(Key::B);
    assert!(bench.nav.ask.is_none(), "a plain cancel answers at once");
}
