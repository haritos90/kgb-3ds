//! The store: keyframes, lagging pages, watchers, pace and budget.

use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::*;
use crate::config::Settings;
use crate::mirror::{BOTTOM, Coded, Damage, HEADER_BYTES, TOP, Target, decode, encode_changes, encode_whole};
use crate::state::{Job, Kind, Reach, Subject};
use crate::tests::waiting::{LONG, at_once};

/// Both screens as a page holds them.
struct Page {
    top: Vec<u16>,
    bottom: Vec<u16>,
}

impl Page {
    fn new() -> Page {
        Page { top: vec![0; TOP.pixels()], bottom: vec![0; BOTTOM.pixels()] }
    }

    fn read(&mut self, answer: &[u8]) -> Result<Header, Damage> {
        let top = Target { shape: TOP, pixels: &mut self.top };
        decode(answer, top, Target { shape: BOTTOM, pixels: &mut self.bottom })
    }
}

/// The app's side: its screens, shadow and coded spans.
struct App {
    top: Vec<u16>,
    bottom: Vec<u16>,
    shadow: Page,
    coded: [Vec<u8>; 2],
}

impl App {
    fn new() -> App {
        App {
            top: vec![0; TOP.pixels()],
            bottom: vec![0; BOTTOM.pixels()],
            shadow: Page::new(),
            coded: [vec![], vec![]],
        }
    }

    /// Paints `count` top pixels from `at` with `colour`.
    fn paint(&mut self, at: usize, count: usize, colour: u16) {
        self.top[at..at + count].fill(colour);
    }

    /// The picture `due` asks for, with `marks`.
    fn picture(&mut self, due: Due, marks: Marks) -> Picture<'_> {
        let [top, bottom] = &mut self.coded;
        let (top_spans, bottom_spans) = if due == Due::Whole {
            top.clear();
            bottom.clear();
            self.shadow.top.copy_from_slice(&self.top);
            self.shadow.bottom.copy_from_slice(&self.bottom);
            (encode_whole(TOP, &self.top, top), encode_whole(BOTTOM, &self.bottom, bottom))
        } else {
            (
                changes(TOP, &mut self.shadow.top, &self.top, top),
                changes(BOTTOM, &mut self.shadow.bottom, &self.bottom, bottom),
            )
        };
        let top_spans = if marks.withheld.top { 0 } else { top_spans };
        let top = Coded { spans: top_spans, bytes: if marks.withheld.top { &[] } else { top } };
        let bottom = Coded { spans: bottom_spans, bytes: bottom };
        Picture { marks, is_whole: due == Due::Whole, top, bottom, ..Picture::default() }
    }
}

fn changes(shape: crate::mirror::Shape, shadow: &mut [u16], now: &[u16], out: &mut Vec<u8>) -> u32 {
    let mut columns = Vec::new();
    out.clear();
    crate::mirror::compare(shape, shadow, now, &mut columns);
    encode_changes(shape, shadow, now, &columns, out)
}

fn after(start: Instant, millis: u64) -> Instant {
    start + Duration::from_millis(millis)
}

/// Page `id`'s answer to `since`, or why none goes.
fn ask(store: &mut Store, id: u32, since: u32, now: Instant) -> Result<Vec<u8>, Plan> {
    let is_known = store.hear(id, now).expect("a place for the page");
    let plan = store.plan(since, is_known);
    store.wants_keyframe |= plan == Plan::Lacks;
    match plan {
        Plan::Keyframe | Plan::Ring(_) => store.answer(plan, false, false, now).map(|parts| parts.concat()).ok_or(plan),
        Plan::Waits | Plan::Lacks => Err(plan),
    }
}

#[test]
fn a_new_page_gets_a_keyframe_then_every_change_after() {
    let (mut store, mut app, mut page, start) = (Store::default(), App::new(), Page::new(), Instant::now());
    assert_eq!(ask(&mut store, 7, 0, start), Err(Plan::Lacks));
    assert_eq!(store.due(start, false), Some(Due::Whole));
    app.paint(100, 500, 0x1234);
    store.keep(&app.picture(Due::Whole, Marks::default()), start);
    let header = page.read(&ask(&mut store, 7, 0, start).unwrap()).unwrap();
    assert!(header.flags.is_keyframe && header.number == 1 && page.top == app.top);
    for (number, at) in (2..12).zip((1..).map(|step| after(start, step * 100))) {
        app.paint(number as usize * 1000, 30, number as u16);
        assert_eq!(store.due(at, false), Some(Due::Changes));
        store.keep(&app.picture(Due::Changes, Marks::default()), at);
        let header = page.read(&ask(&mut store, 7, number - 1, at).unwrap()).unwrap();
        assert!(!header.flags.is_keyframe && header.number == number && page.top == app.top);
    }
    assert_eq!(ask(&mut store, 7, 11, start), Err(Plan::Waits));
}

#[test]
fn a_lagging_page_gets_every_change_at_once_or_a_keyframe() {
    let (mut store, mut app, start) = (Store::default(), App::new(), Instant::now());
    ask(&mut store, 1, 0, start).unwrap_err();
    store.keep(&app.picture(Due::Whole, Marks::default()), start);
    let mut behind = Page::new();
    behind.read(&ask(&mut store, 1, 0, start).unwrap()).unwrap();
    for number in 2..=6 {
        app.paint(number * 700, 9, 0xFFFF);
        store.keep(&app.picture(Due::Changes, Marks::default()), start);
    }
    // Five changes after the keyframe: it leads on still.
    let header = behind.read(&ask(&mut store, 1, 1, start).unwrap()).unwrap();
    assert!(!header.flags.is_keyframe && header.number == 6 && behind.top == app.top);
    for number in 7..=12 {
        app.paint(number * 700, 9, 0xF00F);
        store.keep(&app.picture(Due::Changes, Marks::default()), start);
    }
    assert!(store.keyframe.is_none() && store.ring.len() == RING_PICTURES, "eight changes, no keyframe");
    assert_eq!(store.ring.front().map(|kept| kept.number), Some(5));
    assert_eq!(ask(&mut store, 1, 6, start).map(|answer| !answer.is_empty()), Ok(true), "change 7 is kept");
    assert_eq!(ask(&mut store, 1, 2, start), Err(Plan::Lacks), "change 3 is gone");
    assert_eq!(store.due(after(start, 100), false), Some(Due::Whole));
    store.keep(&app.picture(Due::Whole, Marks::default()), start);
    let header = behind.read(&ask(&mut store, 1, 2, start).unwrap()).unwrap();
    assert!(header.flags.is_keyframe && behind.top == app.top && store.ring.is_empty());
}

#[test]
fn a_third_page_is_refused_until_a_silent_one_leaves() {
    let (mut store, start) = (Store::default(), Instant::now());
    assert_eq!((store.hear(1, start), store.hear(2, start)), (Some(false), Some(false)));
    assert_eq!(store.hear(3, start), None);
    assert_eq!(store.hear(2, after(start, 9_000)), Some(true));
    store.tidy(after(start, 10_000));
    assert_eq!(store.watchers(), 1, "page 1 was silent ten seconds");
    assert_eq!(store.hear(3, after(start, 10_000)), Some(false));
}

#[test]
fn pictures_are_let_go_once_the_last_page_was_silent_ten_seconds() {
    let (mut store, mut app, start) = (Store::default(), App::new(), Instant::now());
    store.hear(1, start);
    store.keep(&app.picture(Due::Whole, Marks::default()), start);
    app.paint(0, 240, 5);
    store.keep(&app.picture(Due::Changes, Marks::default()), start);
    assert!(store.held() > 0);
    store.tidy(after(start, 9_999));
    assert!(store.watchers() == 1 && store.held() > 0 && store.is_kept(after(start, 9_999)));
    store.tidy(after(start, 10_000));
    assert_eq!(store.watchers(), 0);
    assert_eq!((store.held(), store.is_kept(after(start, 10_000)), store.newest), (0, false, 2));
}

#[test]
fn pictures_come_ten_a_second_and_two_while_a_transfer_runs() {
    let (mut store, start) = (Store::default(), Instant::now());
    assert_eq!(store.due(start, false), None, "nobody watches");
    store.hear(1, start);
    store.keep(&Picture::default(), start);
    assert_eq!(store.due(after(start, 99), false), None);
    assert_eq!(store.due(after(start, 100), false), Some(Due::Changes));
    assert_eq!(store.due(after(start, 499), true), None);
    assert_eq!(store.due(after(start, 500), true), Some(Due::Changes));
}

/// A picture of `bytes` noise in the top screen's spans.
fn heavy(bytes: usize) -> Vec<u8> {
    (0..bytes).map(|at| (at * 31 % 251) as u8).collect()
}

#[test]
fn a_transfer_holds_answers_to_their_budget() {
    let (mut store, start) = (Store::default(), Instant::now());
    store.hear(1, start);
    store.hear(2, start);
    let spans = heavy(60 * 1024);
    store.keep(&Picture { is_whole: true, top: Coded { spans: 1, bytes: &spans }, ..Picture::default() }, start);
    assert!(store.answer(Plan::Keyframe, true, false, start).is_some(), "an empty window lets one go");
    assert!(store.answer(Plan::Keyframe, true, false, after(start, 1_000)).is_none(), "120 KiB in 2 s is too much");
    assert!(store.answer(Plan::Keyframe, false, false, after(start, 1_000)).is_some(), "no transfer, no budget");
    assert_eq!(store.due(after(start, 1_000), true), None, "no pictures while it is spent");
    store.tidy(after(start, 3_000));
    assert!(store.answer(Plan::Keyframe, true, false, after(start, 3_000)).is_some());
}

#[test]
fn a_withheld_screen_sends_no_pixels_of_any_picture() {
    let (mut store, mut app, start) = (Store::default(), App::new(), Instant::now());
    store.hear(1, start);
    app.paint(0, 2400, 0xABCD);
    store.keep(&app.picture(Due::Whole, Marks::default()), start);
    app.paint(4800, 240, 0x1111);
    store.keep(&app.picture(Due::Changes, Marks::default()), start);
    let withheld = Marks { withheld: Withheld { top: true, bottom: false }, ..Marks::default() };
    store.keep(&app.picture(Due::Changes, withheld), start);
    let mut page = Page::new();
    let answer = ask(&mut store, 1, 0, start).unwrap();
    let header = page.read(&answer).unwrap();
    assert!(header.flags.marks.withheld.top && header.number == 3);
    assert!(page.top.iter().all(|pixel| *pixel == 0), "no top pixel reached the page");
    assert_eq!(answer[header.size()..header.size() + 4], [0; 4], "no top spans");
    let colour = 0xABCDu16.to_le_bytes();
    assert!(!answer.windows(2).any(|pair| pair == colour), "no top colour in the bytes");
}

#[test]
fn the_app_asks_a_picture_only_while_watched_and_frees_it_after() {
    let state = State::new(Settings::default());
    let start = Instant::now();
    assert!(!state.is_watched() && !state.keeps_pictures());
    state.mirror.store.locked().hear(1, start);
    assert_eq!(state.picture_due(start), Some(Due::Changes));
    assert!(state.is_watched() && state.keeps_pictures());
    state.publish(&Picture::default(), start);
    let transfer = state.begin(Job::new(Kind::Upload, Subject::Name("a.cia".into())), 1, Reach::Anywhere);
    assert_eq!(state.picture_due(after(start, 200)), None, "a transfer slows the pace");
    drop(transfer);
    state.tidy_pictures(after(start, 9_999));
    assert!(state.is_watched() && state.keeps_pictures() && state.picture_bytes() > 0);
    assert_eq!(state.picture_due(after(start, 10_000)), None);
    assert!(!state.is_watched() && !state.keeps_pictures() && state.picture_bytes() == 0);
}

#[test]
fn a_new_access_number_drops_every_picture_made_before_it() {
    let settings = Settings { is_pin_enabled: true, ..Settings::default() };
    let (state, start, spans) = (State::new(settings), Instant::now(), heavy(1000));
    state.mirror.store.locked().hear(1, start);
    let whole = Picture { is_whole: true, top: Coded { spans: 1, bytes: &spans }, ..Picture::default() };
    assert_eq!(state.publish(&whole, start), 1);
    let edits: [fn(&mut Settings); 5] = [
        |settings| settings.has_app_password = true,
        |settings| settings.is_pin_enabled = false,
        |settings| settings.is_debug = true,
        |settings| settings.is_pin_enabled = true,
        |settings| settings.is_nand_on = true,
    ];
    // Unrelated, off, unrelated, on, unrelated.
    for (edit, moves) in edits.into_iter().zip([false, true, false, true, false]) {
        let (era, newest) = (state.pin_era(), state.mirror.store.locked().newest);
        assert!(state.edit_settings(edit).is_some());
        assert_eq!(state.pin_era() != era, moves);
        assert_eq!(state.mirror.store.locked().keyframe.is_none(), moves, "the keyframe goes with the PIN");
        let kept = state.publish(&Picture { pin_era: era, ..whole }, start);
        assert_eq!(kept, newest + u32::from(!moves), "one drawn before is dropped");
        let redrawn = Picture { pin_era: state.pin_era(), ..whole };
        assert_eq!(state.publish(&redrawn, start), kept + 1);
        assert!(state.mirror.store.locked().keyframe.is_some());
    }
    // Signing every browser out moves it too.
    let era = state.pin_era();
    state.sign_out_all();
    assert!(state.pin_era() != era && state.mirror.store.locked().keyframe.is_none());
}

#[test]
fn answers_held_at_once_are_at_most_one_per_watcher_slot() {
    let (state, start, spans) = (State::new(Settings::default()), Instant::now(), heavy(1000));
    let ask = |watcher, since| Ask { watcher, since, until: Instant::now() };
    let answer = |watched| match watched {
        Watch::Answer(answer) => Some(answer),
        Watch::Nothing | Watch::Full => None,
    };
    let whole = Picture { is_whole: true, top: Coded { spans: 1, bytes: &spans }, ..Picture::default() };
    assert!(answer(state.watch(ask(1, 0), &|| true)).is_none(), "nothing to send yet");
    state.publish(&whole, start);
    state.publish(&Picture { is_whole: false, ..whole }, start);
    let first = answer(state.watch(ask(1, 0), &|| true)).expect("a keyframe");
    assert!(answer(state.watch(ask(1, 1), &|| true)).is_none(), "its next waits until it is sent");
    let second = answer(state.watch(ask(2, 0), &|| true)).expect("the other page's");
    // Both fall silent; a new page waits for one.
    state.tidy_pictures(Instant::now() + PICTURES_KEPT);
    assert_eq!(state.mirror.store.locked().watchers(), 0);
    assert!(answer(state.watch(ask(3, 0), &|| true)).is_none());
    state.publish(&whole, start);
    assert!(answer(state.watch(ask(3, 0), &|| true)).is_none(), "two answers are on their way");
    drop(first);
    let third = answer(state.watch(ask(3, 0), &|| true)).expect("one was sent");
    drop((second, third));
    assert_eq!(state.mirror.store.locked().sending, 0);
}

#[test]
fn a_keyframe_goes_to_a_page_at_most_once_a_pace() {
    let (state, mut app, start) = (State::new(Settings::default()), App::new(), Instant::now());
    let ask = |until| Ask { watcher: 1, since: 0, until };
    assert!(matches!(state.watch(ask(start), &|| true), Watch::Nothing));
    for (at, pixel) in app.top.iter_mut().enumerate() {
        *pixel = (at as u16).wrapping_mul(40503);
    }
    state.publish(&app.picture(Due::Whole, Marks::default()), start);
    let size = |watched| if let Watch::Answer(answer) = watched { answer.size() } else { 0 };
    // Each keyframe went between its two times.
    let next = |is_patient: bool| {
        let (before, until) = (Instant::now(), Instant::now() + if is_patient { LONG } else { Duration::ZERO });
        let bytes = at_once(|| size(state.watch(ask(until), &|| !is_patient)));
        (bytes > 150 * 1024).then(|| (before, Instant::now()))
    };
    let mut last = next(false).expect("the first goes at once");
    for is_patient in (0..200).map(|_| false).chain([true; 3]) {
        let sent = next(is_patient);
        assert!(sent.is_some() || !is_patient, "it goes once the pace passed");
        if let Some(sent) = sent {
            assert!(sent.1 - last.0 >= PICTURE_PACE, "a second keyframe within the pace");
            last = sent;
        }
    }
}

/// Two pages watch a keyframe; whether each still gets it.
fn two_watch(state: &Arc<State>, spans: &[u8]) {
    let ask = |watcher| Ask { watcher, since: 0, until: Instant::now() };
    state.watch(ask(1), &|| true);
    state.watch(ask(2), &|| true);
    state.publish(
        &Picture { is_whole: true, top: Coded { spans: 1, bytes: spans }, ..Picture::default() },
        Instant::now(),
    );
}

#[test]
fn a_leave_for_an_unknown_page_changes_nothing() {
    let (state, spans) = (State::new(Settings::default()), heavy(1000));
    two_watch(&state, &spans);
    let held = state.picture_bytes();
    state.leave(9);
    assert!(state.is_watched() && state.keeps_pictures() && state.picture_bytes() == held);
    assert_eq!(state.mirror.store.locked().watchers(), 2);
}

#[test]
fn a_page_leaving_frees_nothing_the_other_needs_and_the_last_frees_all() {
    let (state, spans) = (State::new(Settings::default()), heavy(1000));
    two_watch(&state, &spans);
    let held = state.picture_bytes();
    state.leave(1);
    assert!(state.is_watched() && state.picture_bytes() == held);
    let ask = Ask { watcher: 2, since: 0, until: Instant::now() };
    assert!(matches!(state.watch(ask, &|| true), Watch::Answer(_)), "the other page is answered");
    state.leave(2);
    assert!(!state.is_watched() && !state.keeps_pictures());
    assert_eq!(
        (state.picture_bytes(), state.picture_due(Instant::now()), state.mirror.store.locked().newest),
        (0, None, 1)
    );
}

#[test]
fn numbers_from_the_future_reused_ids_and_two_pages_stay_right() {
    let (mut store, mut app, start) = (Store::default(), App::new(), Instant::now());
    ask(&mut store, 1, 0, start).unwrap_err();
    app.paint(0, 500, 0x1111);
    store.keep(&app.picture(Due::Whole, Marks::default()), start);
    let (mut first, mut second) = (Page::new(), Page::new());
    first.read(&ask(&mut store, 1, 0, start).unwrap()).unwrap();
    for number in 2..=4 {
        app.paint(number * 900, 20, number as u16);
        store.keep(&app.picture(Due::Changes, Marks::default()), start);
    }
    // Numbers never given out; a reused id starting over.
    for (id, since) in [(2, 99), (2, u32::MAX), (1, 0)] {
        let mut page = Page::new();
        let header = page.read(&ask(&mut store, id, since, start).unwrap()).unwrap();
        assert!(header.flags.is_keyframe && header.number == 4 && page.top == app.top, "page {id} since {since}");
    }
    let header = first.read(&ask(&mut store, 1, 1, start).unwrap()).unwrap();
    assert!(!header.flags.is_keyframe && first.top == app.top);
    second.read(&ask(&mut store, 2, 0, start).unwrap()).unwrap();
    assert_eq!(second.top, app.top);
    assert_eq!(ask(&mut store, 2, 4, start), Err(Plan::Waits));
}

#[test]
fn the_ring_and_keyframe_stay_within_their_bytes() {
    let (mut store, start) = (Store::default(), Instant::now());
    store.hear(1, start);
    let (whole, big) = (heavy(100 * 1024), heavy(40 * 1024));
    store.keep(&Picture { is_whole: true, top: Coded { spans: 1, bytes: &whole }, ..Picture::default() }, start);
    for _ in 0..20 {
        store.keep(&Picture { top: Coded { spans: 1, bytes: &big }, ..Picture::default() }, start);
        assert!(store.ring_bytes <= RING_BYTES && store.ring.len() <= RING_PICTURES);
    }
    let huge = heavy(300 * 1024);
    store.keep(&Picture { top: Coded { spans: 1, bytes: &huge }, ..Picture::default() }, start);
    assert_eq!((store.ring.len(), store.ring_bytes), (1, huge.len()), "one picture past the bound stays alone");
}

mod limits;

/// The answers `tools/test_web_remote.py` reads with the page's decoder.
const PAGE_FIXTURE: &[u8] = include_bytes!("../../../../tools/fixtures/remote-answers.bin");

/// The verdict, the answer, then both screens' digests after.
fn record(out: &mut Vec<u8>, page: &mut Page, answer: &[u8]) -> u8 {
    let verdict = match page.read(answer) {
        Ok(_) => 0,
        Err(Damage::Header) => 1,
        Err(Damage::Short) => 2,
        Err(Damage::Place) => 3,
        Err(Damage::Pixels) => 4,
        Err(Damage::Trailing) => 5,
    };
    out.push(verdict);
    out.extend_from_slice(&(answer.len() as u32).to_le_bytes());
    out.extend_from_slice(answer);
    for pixels in [&page.top, &page.bottom] {
        let bytes: Vec<u8> = pixels.iter().flat_map(|pixel| pixel.to_le_bytes()).collect();
        out.extend_from_slice(&Sha256::digest(bytes));
    }
    verdict
}

/// Answers the store writes: whole, changed, withheld, marked, damaged.
fn page_answers() -> Vec<Vec<u8>> {
    let (mut store, mut app, start) = (Store::default(), App::new(), Instant::now());
    store.hear(2, start);
    // Blocks code as runs, ramps as literals.
    for (at, pixel) in app.top.iter_mut().enumerate() {
        let (x, y) = (at / TOP.h, at % TOP.h);
        *pixel = if x % 200 == 9 { (y * 257) as u16 } else { [0x18E3, 0xFFFF][(x / 100 + y / 80) % 2] };
    }
    for (at, pixel) in app.bottom.iter_mut().enumerate() {
        *pixel = if at / BOTTOM.h == 77 { (at % BOTTOM.h * 3) as u16 } else { [0x07E0, 0x001F][at % BOTTOM.h / 120] };
    }
    store.keep(&app.picture(Due::Whole, Marks::default()), start);
    let whole = ask(&mut store, 1, 0, start).unwrap();
    // Two changes to one column: the later wins.
    app.paint(100 * TOP.h + 10, 30, 0xF800);
    store.keep(&app.picture(Due::Changes, Marks::default()), start);
    app.paint(100 * TOP.h + 20, 40, 0x001F);
    app.bottom[200 * BOTTOM.h..201 * BOTTOM.h].fill(0x1234);
    store.keep(&app.picture(Due::Changes, Marks::default()), start);
    let changes = ask(&mut store, 1, 1, start).unwrap();
    app.paint(300 * TOP.h, TOP.h, 0);
    app.bottom[10..50].fill(0xABCD);
    let withheld = Marks { withheld: Withheld { top: true, bottom: false }, ..Marks::default() };
    store.keep(&app.picture(Due::Changes, withheld), start);
    let hidden = ask(&mut store, 1, 3, start).unwrap();
    // Every mark and field, as busy debug pages see them.
    let later = after(start, 3_000);
    store.tidy(later);
    app.bottom[..5].fill(0x5555);
    let marks = Marks { is_dark: true, is_closing: true, ..Marks::default() };
    let readout = Readout { draw_us: 1_500, compare_us: 250, encode_us: 4_000, top_bytes: 0, bottom_bytes: 12 };
    let picture = app.picture(Due::Changes, marks);
    store.keep(&Picture { slide: Slide::Left, console_only: ConsoleOnly::ButtonTest, readout, ..picture }, later);
    let is_known = store.hear(1, later).unwrap();
    let plan = store.plan(4, is_known);
    let marked = store.answer(plan, true, true, later).unwrap().concat();
    let scanning = Picture { console_only: ConsoleOnly::Scanning, ..app.picture(Due::Whole, Marks::default()) };
    store.keep(&scanning, later);
    let again = ask(&mut store, 2, 0, later).unwrap();
    // A damage per check; the first span is bytes 13-16.
    let edited = |edits: &[(usize, u8)]| {
        let mut answer = changes.clone();
        edits.iter().for_each(|&(at, byte)| answer[at] = byte);
        answer
    };
    let mut short_readout = changes[..HEADER_BYTES].to_vec();
    short_readout[1] |= 64;
    let damaged = [
        Vec::new(),
        changes[..HEADER_BYTES - 1].to_vec(),
        edited(&[(0, 2)]),
        edited(&[(2, 3)]),
        edited(&[(8, 5)]),
        short_readout,
        changes[..changes.len() - 1].to_vec(),
        [changes.as_slice(), &[0]].concat(),
        edited(&[(13, 0x90), (14, 0x01)]),
        edited(&[(15, 235), (16, 5)]),
        edited(&[(16, 0)]),
    ];
    [vec![whole], damaged.to_vec(), vec![changes, hidden, marked, again]].concat()
}

#[test]
fn the_page_decoder_is_tested_on_what_the_store_writes_now() {
    let (mut page, mut written) = (Page::new(), Vec::new());
    let verdicts: Vec<u8> = page_answers().iter().map(|answer| record(&mut written, &mut page, answer)).collect();
    assert_eq!(verdicts, [0, 1, 1, 1, 1, 1, 1, 2, 5, 3, 3, 4, 0, 0, 0, 0]);
    assert!(written == PAGE_FIXTURE, "the answers changed: write them to tools/fixtures/remote-answers.bin");
}
