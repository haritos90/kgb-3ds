//! Watching the screens: long polls, watchers, the PIN, the budget.

use std::cell::Cell;
use std::io::{ErrorKind, Read, Write};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use server::config::Settings;
use server::host::HostSystem;
use server::http::Deadlines;
use server::mirror::{
    BOTTOM, Coded, HEADER_BYTES, Header, Marks, Picture, TOP, Target, Withheld, compare, decode, encode_changes,
    encode_whole,
};
use server::net::Timeouts;
use server::period::{PICTURE_BUDGET_WINDOW, PICTURE_PACE, PICTURES_KEPT};
use server::state::{Due, State};

use crate::fixture::{Client, Fixture, PATIENT, Response, pass, spawn, wait_until};
use crate::waiting::{PATIENCE, is_silent, wait_some};

const RIGHT: (&str, &str) = ("Authorization", "Basic dXNlcjoxMjM0NTY=");
/// The header every request of the page carries.
const PAGE: (&str, &str) = ("X-Requested-With", "XMLHttpRequest");

fn path(watcher: u32, since: u32) -> String {
    format!("/:api/remote/frame?since={since}&w={watcher}")
}

/// Asks on a new connection; the reply comes by channel.
fn ask_later(
    fixture: &Fixture,
    watcher: u32,
    since: u32,
    headers: &'static [(&'static str, &'static str)],
) -> Receiver<Response> {
    let (sent, reply) = channel();
    let mut client = fixture.connect();
    let path = path(watcher, since);
    let headers: Vec<_> = [PAGE].iter().chain(headers).copied().collect();
    spawn(move || sent.send(client.request("GET", &path, &headers, b"")).unwrap());
    reply
}

/// Whether page `watcher` watches: only then may it press.
fn watches(fixture: &Fixture, watcher: u32) -> bool {
    fixture.state.press(watcher, "1 k 0", fixture.state.now()).is_ok()
}

/// The app's side: its screens and the page's last picture.
struct App {
    state: Arc<State>,
    top: Vec<u16>,
    shadow: Vec<u16>,
}

impl App {
    fn new(state: &Arc<State>) -> App {
        App { state: state.clone(), top: vec![0; TOP.pixels()], shadow: vec![0; TOP.pixels()] }
    }

    /// Publishes what changed, or both screens whole.
    fn publish(&mut self, whole: bool, marks: Marks) -> u32 {
        let (mut top, mut bottom, mut columns) = (Vec::new(), Vec::new(), Vec::new());
        let spans = if whole {
            self.shadow.copy_from_slice(&self.top);
            encode_bottom(&mut bottom);
            encode_whole(TOP, &self.top, &mut top)
        } else {
            compare(TOP, &self.shadow, &self.top, &mut columns);
            encode_changes(TOP, &mut self.shadow, &self.top, &columns, &mut top)
        };
        let bottom_spans = if whole { BOTTOM.w as u32 } else { 0 };
        let (spans, top) = if marks.withheld.top { (0, Vec::new()) } else { (spans, top) };
        let picture = Picture {
            marks,
            is_whole: whole,
            pin_era: self.state.pin_era(),
            top: Coded { spans, bytes: &top },
            bottom: Coded { spans: bottom_spans, bytes: &bottom },
            ..Picture::default()
        };
        self.state.publish(&picture, self.state.now())
    }

    /// Publishes what the store asks for, once a page asked.
    fn answer_due(&mut self) -> u32 {
        let due = Cell::new(None);
        wait_until(|| {
            due.set(self.state.picture_due(self.state.now() + PICTURE_PACE));
            due.get().is_some()
        });
        self.publish(due.get() == Some(Due::Whole), Marks::default())
    }
}

fn encode_bottom(out: &mut Vec<u8>) {
    encode_whole(BOTTOM, &vec![0x0841; BOTTOM.pixels()], out);
}

/// Reads an answer into fresh screens: header and top.
fn read(answer: &[u8]) -> (Header, Vec<u16>) {
    let (mut top, mut bottom) = (vec![0; TOP.pixels()], vec![0; BOTTOM.pixels()]);
    let target = Target { shape: TOP, pixels: &mut top };
    let header = decode(answer, target, Target { shape: BOTTOM, pixels: &mut bottom }).unwrap();
    (header, top)
}

#[test]
fn a_waiting_question_wakes_on_a_new_picture() {
    let fixture = Fixture::new();
    let mut app = App::new(&fixture.state);
    let reply = ask_later(&fixture, 1, 0, &[]);
    app.top[1000..1300].fill(0xF800);
    let number = app.answer_due();
    let response = reply.recv_timeout(PATIENCE).unwrap();
    assert_eq!((response.status, response.headers["content-type"].as_str()), (200, "application/octet-stream"));
    let (header, top) = read(&response.body);
    assert!(header.flags.is_keyframe && header.number == number && top == app.top);
    let reply = ask_later(&fixture, 1, number, &[]);
    assert!(is_silent(&reply), "nothing is new yet");
    app.top[5000..5010].fill(0x07E0);
    let next = app.publish(false, Marks::default());
    let response = reply.recv_timeout(PATIENCE).unwrap();
    let (header, _) = read(&response.body);
    assert!(!header.flags.is_keyframe && header.number == next);
}

#[test]
fn nothing_new_answers_204_once_the_wait_ends() {
    let picture_wait = Duration::from_millis(300);
    let fixture = Fixture::timed(Timeouts { http: Deadlines { picture_wait, ..PATIENT.http }, ..PATIENT });
    let mut app = App::new(&fixture.state);
    let reply = ask_later(&fixture, 1, 0, &[]);
    let number = app.answer_due();
    assert_eq!(reply.recv().unwrap().status, 200);
    fixture.state.hold_clock(None);
    let asked = Instant::now();
    let response = fixture.call("GET", &path(1, number), &[PAGE], b"");
    assert!(response.status == 204 && asked.elapsed() >= picture_wait, "{}", response.status);
    assert!(!response.headers.contains_key("connection"), "the page keeps its connection");
}

#[test]
fn a_waiting_question_gives_its_worker_back_when_another_queues() {
    let fixture = Fixture::new();
    let mut app = App::new(&fixture.state);
    let reply = ask_later(&fixture, 1, 0, &[]);
    let number = app.answer_due();
    assert_eq!(reply.recv().unwrap().status, 200);
    let poll = ask_later(&fixture, 1, number, &[]);
    // Five stalled uploads take the other workers.
    let busy: Vec<Client> = (0..5)
        .map(|n| {
            let mut client = fixture.connect();
            client.send(format!("PUT /busy{n} HTTP/1.1\r\nHost: x\r\nContent-Length: 999999\r\n\r\nx").as_bytes());
            client
        })
        .collect();
    wait_until(|| fixture.state.transfers().len() == 5);
    let info = ask_info(&fixture);
    let response = poll.recv_timeout(PATIENCE).unwrap();
    assert_eq!(response.status, 204);
    assert_eq!(response.headers.get("connection").map(String::as_str), Some("close"));
    assert_eq!(info.recv_timeout(PATIENCE).unwrap().status, 200);
    drop(busy);
}

/// A page asking again the moment it hears 204.
fn poll_at_once(
    fixture: &Fixture,
    number: u32,
    stop: Arc<std::sync::atomic::AtomicBool>,
) -> (Arc<std::sync::atomic::AtomicUsize>, Receiver<()>) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (polls, (ended, done)) = (Arc::new(AtomicUsize::new(0)), channel());
    let (counted, port) = (polls.clone(), fixture.server.port());
    spawn(move || {
        let mut client = Client::new(port);
        while !stop.load(Ordering::Relaxed) {
            let response = client.request("GET", &path(1, number), &[PAGE], b"");
            counted.fetch_add(1, Ordering::Relaxed);
            if response.status != 204 {
                break;
            }
            // A browser opens another connection once one closes.
            if response.headers.get("connection").is_some_and(|value| value.eq_ignore_ascii_case("close")) {
                client = Client::new(port);
            }
        }
        ended.send(()).unwrap();
    });
    (polls, done)
}

#[test]
fn a_page_asking_again_at_once_still_gives_its_worker_back() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let fixture = Fixture::new();
    let mut app = App::new(&fixture.state);
    let reply = ask_later(&fixture, 1, 0, &[]);
    let number = app.answer_due();
    assert_eq!(reply.recv().unwrap().status, 200);
    let stop = Arc::new(AtomicBool::new(false));
    let (polls, done) = poll_at_once(&fixture, number, stop.clone());
    let busy: Vec<Client> = (0..5)
        .map(|n| {
            let mut client = fixture.connect();
            client.send(format!("PUT /busy{n} HTTP/1.1\r\nHost: x\r\nContent-Length: 999999\r\n\r\nx").as_bytes());
            client
        })
        .collect();
    // The page's question holds the sixth worker.
    wait_until(|| fixture.state.transfers().len() == 5 && fixture.state.connections() == 6);
    let before = polls.load(Ordering::Relaxed);
    let info = ask_info(&fixture).recv_timeout(PATIENCE).unwrap();
    let spun = polls.load(Ordering::Relaxed) - before;
    assert!(info.status == 200 && spun < 10, "{}, asked {spun} times", info.status);
    stop.store(true, Ordering::Relaxed);
    wait_until(|| {
        fixture.state.leave(1);
        done.try_recv().is_ok()
    });
    drop(busy);
}

fn ask_info(fixture: &Fixture) -> Receiver<Response> {
    let (sent, reply) = channel();
    let mut client = fixture.connect();
    spawn(move || sent.send(client.request("GET", "/:api/info", &[], b"")).unwrap());
    reply
}

#[test]
fn a_third_watcher_is_turned_away() {
    let fixture = Fixture::new();
    let (first, second) = (ask_later(&fixture, 1, 0, &[]), ask_later(&fixture, 2, 0, &[]));
    wait_until(|| watches(&fixture, 1) && watches(&fixture, 2));
    let response = fixture.call("GET", &path(3, 0), &[PAGE], b"");
    assert_eq!(response.status, 503);
    assert!(response.text().contains("remote_busy"), "{}", response.text());
    [1, 2].into_iter().for_each(|watcher| fixture.state.leave(watcher));
    assert_eq!((first.recv().unwrap().status, second.recv().unwrap().status), (204, 204));
    let logged = fixture.logged_at_rest();
    assert!(!logged.iter().any(|line| line.contains("remote/frame")), "{logged:?}");
}

#[test]
fn a_question_without_a_watcher_is_refused() {
    let fixture = Fixture::new();
    for asked in ["/:api/remote/frame", "/:api/remote/frame?w=0", "/:api/remote/frame?w=1&since=x"] {
        assert_eq!(fixture.call("GET", asked, &[PAGE], b"").status, 400, "{asked}");
    }
}

#[test]
fn a_withheld_screen_sends_no_pixels() {
    let fixture = Fixture::new();
    let mut app = App::new(&fixture.state);
    app.top.fill(0x1234);
    let reply = ask_later(&fixture, 1, 0, &[]);
    let number = app.answer_due();
    assert_eq!(reply.recv().unwrap().status, 200);
    app.top[..2400].fill(0xBEEF);
    let withheld = Marks { withheld: Withheld { top: true, bottom: false }, ..Marks::default() };
    app.publish(false, withheld);
    for since in [0, number] {
        let response = fixture.call("GET", &path(2, since), &[PAGE], b"");
        let (header, top) = read(&response.body);
        assert!(header.flags.marks.withheld.top, "since {since}");
        assert_eq!(response.body[HEADER_BYTES..HEADER_BYTES + 4], [0; 4], "no top spans");
        assert!(!response.body.windows(2).any(|pair| pair == 0xBEEFu16.to_le_bytes()));
        assert!(top.iter().all(|pixel| *pixel == 0));
    }
}

#[test]
fn a_pin_switched_on_during_the_wait_shuts_the_page_out() {
    let fixture = Fixture::new();
    let mut app = App::new(&fixture.state);
    let reply = ask_later(&fixture, 1, 0, &[]);
    wait_until(|| fixture.state.picture_due(fixture.state.now()).is_some());
    fixture.state.edit_settings(|settings| settings.is_pin_enabled = true);
    app.answer_due();
    let response = reply.recv_timeout(PATIENCE).unwrap();
    assert_eq!(response.status, 401);
    assert!(response.text().contains("unauthorized"), "{}", response.text());
}

#[test]
fn signing_every_browser_out_during_the_wait_shuts_the_page_out() {
    let settings = Settings::default();
    let fixture = Fixture::configured(&settings, HostSystem::default(), None);
    let mut app = App::new(&fixture.state);
    let reply = ask_later(&fixture, 1, 0, &[RIGHT]);
    let number = app.answer_due();
    assert_eq!(reply.recv().unwrap().status, 200);
    let reply = ask_later(&fixture, 1, number, &[RIGHT]);
    assert!(is_silent(&reply), "nothing is new yet");
    fixture.state.sign_out_all();
    app.top[..10].fill(0xFFFF);
    app.publish(false, Marks::default());
    assert_eq!(reply.recv_timeout(PATIENCE).unwrap().status, 401);
}

#[test]
fn a_transfer_slows_the_pictures_and_holds_their_budget() {
    let fixture = Fixture::new();
    let mut app = App::new(&fixture.state);
    let mut upload = fixture.connect();
    upload.send(b"PUT /busy HTTP/1.1\r\nHost: x\r\nContent-Length: 999999\r\n\r\nx");
    wait_until(|| fixture.state.transfers().len() == 1);
    // Noise in 150 columns: a keyframe of about 75 KB.
    for (at, pixel) in app.top[..150 * TOP.h].iter_mut().enumerate() {
        *pixel = (at as u16).wrapping_mul(40503);
    }
    let reply = ask_later(&fixture, 1, 0, &[]);
    let number = app.answer_due();
    let first = reply.recv().unwrap();
    let (header, _) = read(&first.body);
    assert!(header.flags.is_slowed && first.body.len() > 70_000);
    let start = fixture.state.now();
    fixture.state.publish(&Picture::default(), start);
    assert!(fixture.state.picture_due(start + Duration::from_millis(499)).is_none());
    assert!(fixture.state.picture_due(start + Duration::from_millis(500)).is_some());
    let second = ask_later(&fixture, 2, 0, &[]);
    assert!(is_silent(&second), "a second keyframe waits");
    pass(&fixture, PICTURE_BUDGET_WINDOW);
    let second = second.recv_timeout(PATIENCE).unwrap();
    assert_eq!(second.status, 200, "the window has passed");
    assert!(read(&second.body).0.number > number);
    drop(upload);
}

#[test]
fn ten_seconds_without_a_watcher_free_the_pictures() {
    let fixture = Fixture::new();
    let mut app = App::new(&fixture.state);
    let reply = ask_later(&fixture, 1, 0, &[]);
    app.answer_due();
    assert_eq!(reply.recv().unwrap().status, 200);
    assert!(fixture.state.picture_bytes() > 0 && fixture.state.keeps_pictures());
    fixture.state.tidy_pictures(fixture.state.now() + PICTURES_KEPT);
    assert!(!fixture.state.is_watched() && !fixture.state.keeps_pictures());
    assert_eq!(fixture.state.picture_bytes(), 0);
}

#[test]
fn pictures_made_behind_the_pin_never_reach_a_page_once_it_is_off() {
    let settings = Settings::default();
    let fixture = Fixture::configured(&settings, HostSystem::default(), None);
    let mut app = App::new(&fixture.state);
    // Home shows the PIN to the signed-in page.
    app.top[..2400].fill(0xBEEF);
    let reply = ask_later(&fixture, 1, 0, &[RIGHT]);
    app.answer_due();
    assert_eq!(reply.recv().unwrap().status, 200);
    assert_eq!(fixture.call("GET", &path(2, 0), &[PAGE], b"").status, 401, "behind the PIN");
    fixture.state.edit_settings(|settings| settings.is_pin_enabled = false);
    let reply = ask_later(&fixture, 2, 0, &[]);
    // Drawn again with the switch off: no PIN.
    app.top[..2400].fill(0x0841);
    wait_until(|| fixture.state.picture_due(fixture.state.now() + PICTURE_PACE) == Some(Due::Whole));
    app.publish(true, Marks::default());
    let response = reply.recv_timeout(PATIENCE).unwrap();
    let (header, top) = read(&response.body);
    assert!(response.status == 200 && header.flags.is_keyframe && top == app.top);
    assert!(!response.body.windows(2).any(|pair| pair == 0xBEEFu16.to_le_bytes()), "no picture of the PIN");
}

#[test]
fn one_page_id_holds_one_long_poll_at_a_time() {
    let fixture = Fixture::new();
    let mut older = ask_later(&fixture, 1, 0, &[]);
    wait_until(|| watches(&fixture, 1));
    for _ in 0..3 {
        // The older one ends as the newer one is heard.
        let newer = ask_later(&fixture, 1, 0, &[]);
        assert_eq!(older.recv_timeout(PATIENCE).unwrap().status, 204);
        older = newer;
    }
    assert!(is_silent(&older), "the newest waits");
    fixture.state.leave(1);
    assert_eq!(older.recv_timeout(PATIENCE).unwrap().status, 204);
}

#[test]
fn a_page_that_leaves_ends_its_question_and_frees_everything_at_once() {
    let fixture = Fixture::new();
    let mut app = App::new(&fixture.state);
    let reply = ask_later(&fixture, 1, 0, &[]);
    let number = app.answer_due();
    assert_eq!(reply.recv().unwrap().status, 200);
    let waiting = ask_later(&fixture, 1, number, &[]);
    let leave = |asked: &str| fixture.call("DELETE", asked, &[PAGE], b"").status;
    assert_eq!((leave("/:api/remote/frame?w=0"), leave("/:api/remote/frame?w=9")), (400, 204));
    assert!(is_silent(&waiting), "its page still watches");
    // Again while the question is still on its way in.
    let ended = wait_some(
        || {
            assert_eq!(leave(&path(1, 0)), 204);
            waiting.try_recv().ok()
        },
        "its question's end",
    );
    assert_eq!(ended.status, 204);
    let state = &fixture.state;
    assert!(!state.is_watched() && !state.keeps_pictures() && state.picture_bytes() == 0);
}

#[test]
fn leaving_is_guarded_like_watching() {
    let settings = Settings::default();
    let fixture = Fixture::configured(&settings, HostSystem::default(), None);
    assert_eq!(fixture.call("DELETE", &path(1, 0), &[PAGE], b"").status, 401);
    assert_eq!(fixture.call("DELETE", &path(1, 0), &[PAGE, RIGHT], b"").status, 204);
}

#[test]
fn pages_that_stop_reading_let_go_of_their_answers_within_five_seconds() {
    let fixture = Fixture::new();
    let state = fixture.state.clone();
    // Fills loopback's large buffers as 32 KiB fill the console's.
    let big = vec![0x5A; 5 * 1024 * 1024];
    let picture = |is_whole| Picture {
        is_whole,
        pin_era: state.pin_era(),
        top: Coded { spans: 1, bytes: &big },
        ..Picture::default()
    };
    let reading = ask_later(&fixture, 9, 0, &[]);
    wait_until(|| state.picture_due(state.now()).is_some());
    state.publish(&picture(true), state.now());
    assert_eq!(reading.recv_timeout(PATIENCE).unwrap().status, 200);
    state.publish(&picture(false), state.now());
    // Two pages ask for everything, then never read a byte.
    let mut stalled = Vec::new();
    for (watcher, before) in [(1, 9), (2, 1)] {
        let mut client = fixture.connect();
        client.send(
            format!("GET {} HTTP/1.1\r\nHost: x\r\nX-Requested-With: XMLHttpRequest\r\n\r\n", path(watcher, 0))
                .as_bytes(),
        );
        // Heard, it has its answer.
        wait_until(|| watches(&fixture, watcher));
        assert_eq!(fixture.call("DELETE", &path(before, 0), &[PAGE], b"").status, 204);
        stalled.push(client);
    }
    assert_eq!(fixture.call("DELETE", &path(2, 0), &[PAGE], b"").status, 204);
    assert!(!state.is_watched() && state.picture_bytes() == 0, "both have left");
    // A new page gets the keyframe the app draws.
    let mut app = App::new(&state);
    let reply = ask_later(&fixture, 3, 0, &[]);
    app.answer_due();
    assert_eq!(reply.recv_timeout(PATIENCE).unwrap().status, 200, "the stalled answers let go");
    // Their workers close the connections half sent.
    for mut client in stalled {
        // Read only once closed: reading lets the rest come.
        wait_until(|| client.input.get_mut().0.write_all(b"x").is_err());
        let mut got = Vec::new();
        let ended = client.input.read_to_end(&mut got);
        assert!(!ended.is_err_and(|error| error.kind() == ErrorKind::TimedOut) && got.len() < 2 * big.len());
    }
}

#[test]
fn a_picture_tag_elsewhere_can_neither_watch_nor_end_watching() {
    let fixture = Fixture::new();
    let state = &fixture.state;
    // As another site's image or link asks: without the header.
    assert_eq!(fixture.call("GET", &path(1, 0), &[], b"").status, 403);
    assert!(!state.is_watched() && state.picture_due(state.now()).is_none(), "no slot taken, nothing drawn");
    let reply = ask_later(&fixture, 1, 0, &[]);
    wait_until(|| state.is_watched());
    assert_eq!(fixture.call("DELETE", &path(1, 0), &[], b"").status, 403);
    assert!(state.is_watched(), "the page still watches");
    assert_eq!(fixture.call("DELETE", &path(1, 0), &[PAGE], b"").status, 204);
    assert_eq!(reply.recv_timeout(PATIENCE).unwrap().status, 204);
}
