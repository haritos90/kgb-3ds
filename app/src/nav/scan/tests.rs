//! The scan screen: hints, outline, endings and hand-over.

mod adding;
mod hints;
mod opening;

use std::path::Path;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use server::failure::{Failure, Fault};
use server::state::LogSince;
use ui::model::{Bottom, BottomScreen, Corner, Key, QrCode, Tab, Tone, Top, Touch};
use ui::qr::{Point, Polarity};
use ui::screens::{BOTTOM, draw_bottom};
use ui::{Canvas, Label, Language};

use super::reading::{Exchange, Found, Seen, corner};
use super::{Caller, Ending, Scan, ScannedText, Stage};
use crate::language;
use crate::nav::Flow;
use crate::nav::confirm::Ask;
use crate::nav::files::prompts::Blocked;
use crate::period::{CONFIRM_GUARD, SCAN_FOUND_SHOWN, SCAN_PICTURE_WAIT};
use crate::platform::{Ended, PIXELS, UpdateStage, WIDTH};
use crate::tests::{Bench, Lens, answered};

const MOMENT: Duration = Duration::from_millis(1);
const THIS_FILE: &str = "nav/scan/tests.rs";
/// Long enough for a reader thread on a busy machine.
const PATIENT: Duration = Duration::from_secs(20);
const LINK: &str = "http://192.168.1.20/lantern-quest.cia";
const CORNERS: [Corner; 4] =
    [Corner { x: 120, y: 40 }, Corner { x: 280, y: 44 }, Corner { x: 276, y: 200 }, Corner { x: 118, y: 196 }];

fn plain(shade: u16) -> Arc<[u16]> {
    vec![shade; PIXELS].into()
}

/// A scan on `lens` from `at`, without a reader thread.
fn looking(lens: &Arc<Lens>, at: Instant) -> Scan {
    let camera = lens.open().unwrap();
    let stage = Stage::Looking { camera, fresh_at: at };
    Scan { caller: Caller::RemoteInstall, stage, exchange: Arc::default(), shown: None }
}

fn hint(scan: &Scan) -> (String, Tone) {
    let Bottom::Scan(card) = scan.bottom() else { panic!("no scan card") };
    (card.hint.text, card.hint.tone)
}

fn said(label: Label, tone: Tone) -> (String, Tone) {
    (language::string(label), tone)
}

/// A scan whose reader read `LINK` from its first picture.
fn read_at(lens: &Arc<Lens>, at: Instant) -> Scan {
    let mut scan = looking(lens, at);
    lens.show(plain(1));
    assert_eq!(scan.step(at), None);
    let picture = scan.shown.clone().unwrap();
    scan.exchange.tell(Polarity::DarkOnLight, Ok(Found { text: LINK.into(), corners: CORNERS, picture }));
    assert_eq!(scan.step(at), None);
    scan
}

#[test]
fn each_reader_result_says_its_own_hint() {
    let (lens, at) = (Arc::new(Lens::default()), Instant::now());
    let scan = looking(&lens, at);
    assert_eq!(hint(&scan), (String::new(), Tone::Muted));
    let said_for = [
        (Seen::NotFound, said(Label::ScanNothing, Tone::Muted)),
        (Seen::Unreadable, said(Label::ScanUnreadable, Tone::Warn)),
        (Seen::Refused, said(Label::ScanRefused, Tone::Bad)),
        (Seen::NoLink, said(Label::ScanNoLink, Tone::Warn)),
    ];
    for (seen, expected) in said_for {
        let scan = looking(&lens, at);
        scan.exchange.tell(Polarity::DarkOnLight, Err(seen));
        assert_eq!(hint(&scan), expected, "{seen:?}");
    }
}

#[test]
fn the_hint_is_the_stronger_of_what_each_polarity_saw_last() {
    let lens = Arc::new(Lens::default());
    let scan = looking(&lens, Instant::now());
    scan.exchange.tell(Polarity::DarkOnLight, Err(Seen::Unreadable));
    scan.exchange.tell(Polarity::LightOnDark, Err(Seen::NotFound));
    assert_eq!(hint(&scan), said(Label::ScanUnreadable, Tone::Warn));
    // The code left the view: the hint follows.
    scan.exchange.tell(Polarity::DarkOnLight, Err(Seen::NotFound));
    assert_eq!(hint(&scan), said(Label::ScanNothing, Tone::Muted));
}

#[test]
fn the_card_names_its_title_aim_and_cancel_on_b() {
    let lens = Arc::new(Lens::default());
    let Bottom::Scan(card) = looking(&lens, Instant::now()).bottom() else { panic!("no scan card") };
    assert_eq!(card.title, language::string(Label::ScanTitle));
    assert_eq!(card.aim, language::string(Label::ScanAim));
    assert_eq!((card.cancel.key, card.cancel.label), (Key::B, language::string(Label::ButtonCancel)));
}

#[test]
fn corners_land_on_the_nearest_pixel() {
    assert_eq!(corner(Point { x: 10.4, y: 20.6 }), Corner { x: 10, y: 21 });
    assert_eq!(corner(Point { x: -0.4, y: 239.5 }), Corner { x: 0, y: 240 });
}

#[test]
fn the_picture_shows_whole_and_unmarked_while_looking() {
    let (lens, at) = (Arc::new(Lens::default()), Instant::now());
    let mut scan = looking(&lens, at);
    let Top::Scan(before) = scan.top() else { panic!("no viewfinder") };
    assert_eq!((before.picture, before.outline), (None, None));
    let pixels = plain(7);
    lens.show(pixels.clone());
    scan.step(at);
    let Top::Scan(shown) = scan.top() else { panic!("no viewfinder") };
    assert!(shown.picture.is_some_and(|picture| Arc::ptr_eq(&picture, &pixels)));
    assert_eq!(shown.outline, None);
}

#[test]
fn a_read_code_stops_the_camera_and_is_outlined_on_its_picture() {
    let (lens, at) = (Arc::new(Lens::default()), Instant::now());
    let scan = read_at(&lens, at);
    assert!(!lens.is_open());
    let Top::Scan(shown) = scan.top() else { panic!("no viewfinder") };
    assert_eq!(shown.outline, Some(CORNERS));
    assert!(shown.picture.is_some());
    // The other polarity's last word would contradict the outline.
    assert_eq!(hint(&scan), (String::new(), Tone::Muted));
}

#[test]
fn the_text_is_handed_on_once_after_its_moment() {
    let (lens, at) = (Arc::new(Lens::default()), Instant::now());
    let mut scan = read_at(&lens, at);
    assert_eq!(scan.step(at + SCAN_FOUND_SHOWN.saturating_sub(MOMENT)), None);
    assert_eq!(scan.step(at + SCAN_FOUND_SHOWN), Some(Ending::Read(ScannedText(LINK.into()))));
    assert_eq!(scan.step(at + SCAN_FOUND_SHOWN), None);
    assert_eq!(scan.step(at + 2 * SCAN_FOUND_SHOWN), None);
}

#[test]
fn a_halted_camera_ends_as_cancelled_and_a_failed_one_with_its_fault() {
    let (lens, at) = (Arc::new(Lens::default()), Instant::now());
    let mut scan = looking(&lens, at);
    lens.end(Ended::Halted);
    assert_eq!(scan.step(at), Some(Ending::Cancelled));
    assert!(!lens.is_open());
    assert_eq!(scan.step(at), None);
    let mut scan = looking(&lens, at);
    let busy = Fault::from(Failure::CameraBusy);
    lens.end(Ended::Failed(busy.clone()));
    assert_eq!(scan.step(at), Some(Ending::Failed(busy)));
}

#[test]
fn a_camera_without_new_pictures_fails_after_the_wait() {
    let (lens, at) = (Arc::new(Lens::default()), Instant::now());
    let mut scan = looking(&lens, at);
    assert_eq!(scan.step(at + SCAN_PICTURE_WAIT.saturating_sub(MOMENT)), None);
    let later = at + SCAN_PICTURE_WAIT / 2;
    lens.show(plain(1));
    assert_eq!(scan.step(later), None);
    // The same picture again is no sign of life.
    assert_eq!(scan.step(later + SCAN_PICTURE_WAIT.saturating_sub(MOMENT)), None);
    let frames = Some(Ending::Failed(Failure::CameraFrames.into()));
    assert_eq!(scan.step(later + SCAN_PICTURE_WAIT), frames);
    assert!(!lens.is_open());
}

#[test]
fn only_the_newest_unread_picture_is_offered() {
    let (lens, at) = (Arc::new(Lens::default()), Instant::now());
    let mut scan = looking(&lens, at);
    for shade in 1..=3 {
        lens.show(plain(shade));
        scan.step(at);
    }
    assert_eq!(scan.exchange.next().map(|picture| picture.seq), Some(3));
    scan.exchange.leave();
    assert!(scan.exchange.next().is_none());
}

/// A text's code as the app draws it, camera-sized.
fn code_picture(text: &str) -> Arc<[u16]> {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    let body = Bottom::Qr(QrCode { link: text.into() });
    draw_bottom(&mut canvas, &BottomScreen { tab: Tab::Home, body, prompt: None, flow: None, held: None });
    let margin = (WIDTH as i32 - BOTTOM.0) / 2;
    let pixel = |at: usize| {
        let (x, y) = ((at % WIDTH) as i32 - margin, (at / WIDTH) as i32);
        canvas.pixel(x.clamp(0, BOTTOM.0 - 1), y)
    };
    (0..PIXELS).map(pixel).collect()
}

/// Remote install's chooser on Home, past its guard.
pub fn chooser(name: &str) -> Bench {
    let mut bench = Bench::new(name, Some(&answered()));
    bench.tap(Touch::Tab(Tab::Home));
    bench.press(Key::Y);
    unguarded(&mut bench);
    bench
}

fn unguarded(bench: &mut Bench) {
    bench.nav.ask_since = Instant::now().checked_sub(CONFIRM_GUARD).unwrap();
}

/// The open prompt's title.
fn asked(bench: &mut Bench) -> Option<String> {
    bench.screens().1.prompt.map(|prompt| prompt.title.clone())
}

fn is_chooser(bench: &mut Bench) -> bool {
    asked(bench).as_deref() == Some("Remote install")
}

fn is_scan_screen(bench: &mut Bench) -> bool {
    let (top, bottom) = bench.screens();
    matches!((top.body, bottom.body), (Top::Scan(_), Bottom::Scan(_)))
}

/// The scan screen, opened by Remote install's Scan.
pub fn scanning(name: &str) -> Bench {
    let mut bench = chooser(name);
    assert!(is_chooser(&mut bench));
    assert_eq!(bench.fake.lens.opens(), 0, "nothing opens the camera before");
    bench.press(Key::A);
    assert!(bench.fake.lens.is_open());
    bench
}

/// What the open scan shares with its reader thread.
fn exchange(bench: &Bench) -> Weak<Exchange> {
    bench.nav.scan.open.as_ref().map(|scan| Arc::downgrade(&scan.exchange)).expect("an open scan")
}

/// Whether the reader thread let go in time.
fn is_let_go(exchange: &Weak<Exchange>) -> bool {
    let began = Instant::now();
    while exchange.strong_count() > 0 && began.elapsed() < PATIENT {
        std::thread::yield_now();
    }
    exchange.strong_count() == 0
}

/// Draws until the scan's ending opens a prompt.
fn until_asked(bench: &mut Bench) -> String {
    let began = Instant::now();
    loop {
        if let Some(title) = asked(bench) {
            return title;
        }
        assert!(began.elapsed() < PATIENT, "nothing read");
        std::thread::yield_now();
    }
}

#[test]
fn remote_installs_scan_opens_both_screens_and_b_goes_back_to_its_chooser() {
    let mut bench = scanning("scan-b");
    let (top, bottom) = bench.screens();
    assert!(bottom.prompt.is_none());
    assert!(matches!((top.body, bottom.body), (Top::Scan(_), Bottom::Scan(_))));
    let reader = exchange(&bench);
    bench.press(Key::B);
    assert!(!bench.fake.lens.is_open());
    assert!(is_let_go(&reader));
    assert!(is_chooser(&mut bench));
}

#[test]
fn a_tap_on_cancel_ends_the_scan() {
    let mut bench = scanning("scan-tap");
    bench.tap(Touch::Key(Key::B));
    assert!(!bench.fake.lens.is_open());
    assert!(is_chooser(&mut bench));
}

#[test]
fn other_keys_leave_the_scan_running() {
    let mut bench = scanning("scan-keys");
    for key in [Key::A, Key::X, Key::Y, Key::L, Key::R, Key::Start] {
        bench.press(key);
    }
    assert!(bench.fake.lens.is_open());
}

#[test]
fn dark_screens_an_update_or_home_end_the_scan_as_cancelled() {
    let mut bench = scanning("scan-dark");
    bench.nav.follow_camera(&bench.app, false);
    assert!(!bench.fake.lens.is_open());
    assert!(is_chooser(&mut bench));
    let mut bench = scanning("scan-update");
    bench.fake.update_stage.store(UpdateStage::Updating as u8, std::sync::atomic::Ordering::Relaxed);
    bench.nav.follow_camera(&bench.app, true);
    assert!(!bench.fake.lens.is_open());
    let mut bench = scanning("scan-home");
    bench.fake.lens.end(Ended::Halted);
    assert!(is_chooser(&mut bench));
}

#[test]
fn a_failed_start_says_why_logs_it_then_goes_back_to_the_chooser() {
    let mut bench = chooser("scan-busy");
    bench.fake.lens.refuse(Failure::CameraBusy);
    bench.press(Key::A);
    let (_, bottom) = bench.screens();
    let prompt = bottom.prompt.expect("a prompt");
    assert_eq!(prompt.title, language::string(Label::PromptCannotScan));
    let cause = Failure::CameraBusy.message(language::current());
    assert_eq!(prompt.lines.first().map(|line| line.text.to_lowercase()), Some(cause.to_lowercase()));
    assert_eq!(bench.logged(), format!("READ QR code: {cause}"));
    crate::nav::tests::answer(&mut bench, Key::B);
    assert!(is_chooser(&mut bench));
    bench.press(Key::B);
    assert!(bench.nav.ask.is_none());
}

#[test]
fn no_thread_for_the_reader_closes_the_camera_again() {
    let mut bench = chooser("scan-full-reader");
    bench.fake.scan_full.store(true, std::sync::atomic::Ordering::Relaxed);
    bench.press(Key::A);
    assert_eq!(bench.fake.lens.opens(), 1);
    assert!(!bench.fake.lens.is_open());
    assert_eq!(asked(&mut bench), Some(language::string(Label::PromptCannotScan)));
    // Without a free lane thread, the camera never opens.
    let mut full = chooser("scan-full");
    full.fake.is_full.store(true, std::sync::atomic::Ordering::Relaxed);
    full.press(Key::A);
    assert_eq!(full.fake.lens.opens(), 0);
    assert!(!full.fake.lens.is_open());
    assert_eq!(asked(&mut full), Some(language::string(Label::PromptCannotScan)));
}

#[test]
fn a_scanned_link_is_asked_about_as_a_typed_one() {
    let mut bench = scanning("scan-read");
    let reader = exchange(&bench);
    let pixels = code_picture(LINK);
    bench.fake.lens.show(pixels.clone());
    assert_eq!(until_asked(&mut bench), "Install?");
    assert!(matches!(&bench.nav.ask, Some(Ask::InstallLinks { links }) if links == &[LINK]));
    assert!(!bench.fake.lens.is_open() && is_let_go(&reader));
    assert_eq!(Arc::strong_count(&pixels), 1, "a picture outlived the scan");
    assert!(bench.nav.scan.open.is_none());
    assert_eq!(bench.fake.lens.opens(), 1);
}

#[test]
fn a_tap_presses_the_button_under_it_whichever_is_lit() {
    let mut bench = chooser("scan-remote-tap");
    bench.press(Key::Down);
    assert_eq!(bench.screens().1.prompt.map(|prompt| prompt.cursor), Some(1), "Type a link lit");
    assert!(matches!(bench.tap(Touch::Key(Key::A)), Flow::Stay), "no keyboard");
    assert!(bench.fake.lens.is_open(), "the tap on Scan scans");
    bench.press(Key::B);
    unguarded(&mut bench);
    assert!(matches!(bench.tap(Touch::Key(Key::Y)), Flow::Type(_)), "Scan lit, Type a link types");
    assert_eq!(bench.fake.lens.opens(), 1);
}

#[test]
fn the_choosers_key_line_leaves_keys_to_its_buttons() {
    let mut bench = chooser("scan-remote-hints");
    for _ in 0..3 {
        let (top, _) = bench.screens();
        let hints: Vec<(&[Key], &str)> = top.hints.iter().map(|hint| (&*hint.keys, &*hint.label)).collect();
        assert_eq!(hints, [(&[Key::B][..], "Cancel"), (&[Key::A][..], "Select")]);
        bench.press(Key::Down);
    }
}

/// The hint after the next read of `pixels`.
fn read_once(bench: &mut Bench, pixels: &Arc<[u16]>) -> String {
    let reads = |bench: &Bench| bench.nav.scan.open.as_ref().map(|scan| scan.exchange.reads());
    let (before, began) = (reads(bench), Instant::now());
    bench.fake.lens.show(pixels.clone());
    loop {
        let (_, bottom) = bench.screens();
        let Bottom::Scan(card) = bottom.body else { panic!("the scan ended") };
        if reads(bench) != before {
            return card.hint.text;
        }
        assert!(began.elapsed() < PATIENT, "nothing read");
        std::thread::yield_now();
    }
}

/// Every line of the log so far.
fn log(bench: &Bench) -> Vec<String> {
    let text = |fresh: LogSince<'_>| fresh.lines.map(|line| line.text(Language::DEFAULT.locale())).collect();
    bench.app.state.with_log_since(0, text)
}

#[test]
fn a_code_not_of_links_alone_stays_on_the_scan_screen_unsaid() {
    let texts = [
        "WIFI:S:Home;T:WPA;P:secret;;",
        "Meet at the north gate at noon",
        "ftp://files.example.com/lantern-quest.cia",
        "https://files.example.com/a.cia\nlantern-quest.cia\nhttp://192.168.1.31/c.cia",
    ];
    let no_link = language::string(Label::ScanNoLink);
    for (at, text) in texts.into_iter().enumerate() {
        let mut bench = scanning(&format!("scan-no-link-{at}"));
        let logged = log(&bench);
        let pixels = code_picture(text);
        let first = (0..4).map(|_| read_once(&mut bench, &pixels)).position(|hint| hint == no_link);
        assert!(first.is_some(), "{text}");
        // Held in view, read again and again: the same hint.
        for _ in 0..4 {
            assert_eq!(read_once(&mut bench, &pixels), no_link, "{text}");
        }
        assert!(bench.fake.lens.is_open() && bench.nav.ask.is_none(), "{text}");
        let (top, bottom) = bench.screens();
        let Top::Scan(view) = top.body else { panic!("no viewfinder") };
        assert!(view.outline.is_none() && bottom.prompt.is_none());
        let shown = format!("{:?}", bottom.body);
        assert!(text.lines().all(|line| !shown.contains(line)), "{text}");
        assert_eq!(log(&bench), logged, "{text}");
    }
}

#[test]
fn a_code_of_three_links_reaches_one_question() {
    let mut bench = scanning("scan-three");
    let links = ["https://files.example.com/a.cia", "https://files.example.com/b.3dsx", "http://192.168.1.31/c.cia"];
    bench.fake.lens.show(code_picture(&links.join("\n")));
    assert_eq!(until_asked(&mut bench), "Install 3 packages?");
    assert!(matches!(&bench.nav.ask, Some(Ask::InstallLinks { links: asked }) if asked == &links));
}

#[test]
fn a_scanned_link_with_a_password_is_refused_and_its_secret_never_shown_or_logged() {
    let mut bench = scanning("scan-credentials");
    let (user, password) = ("lanternfan", "s3cretpass");
    let secret = format!("https://{user}:{password}@192.168.1.20/lantern-quest.cia");
    bench.fake.lens.show(code_picture(&secret));
    assert_eq!(until_asked(&mut bench), language::string(Label::PromptCannotInstall));
    let name = "https://192.168.1.20/lantern-quest.cia";
    let is_refused = matches!(
        &bench.nav.ask,
        Some(Ask::Blocked { name: shown, why: Blocked::Install(Failure::LinkCredentials) }) if shown == name
    );
    assert!(is_refused, "refused for its credentials, named without them");
    let (top, bottom) = bench.screens();
    let words = format!("{:?} {:?} {:?}", top.body, bottom.body, bottom.prompt).to_lowercase();
    let logged = log(&bench).join("\n").to_lowercase();
    assert!(logged.contains(name), "the refusal is logged by its host and path");
    for part in [user, password] {
        assert!(!words.contains(part) && !logged.contains(part), "{part}");
    }
}

/// The crate's files naming `needle`, this file left out.
fn naming(needle: &str) -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (mut found, mut folders) = (Vec::new(), vec![root.clone()]);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(&root).unwrap().display().to_string();
            if path.is_dir() {
                folders.push(path);
            } else if name != THIS_FILE && std::fs::read_to_string(&path).unwrap().contains(needle) {
                found.push(name);
            }
        }
    }
    found.sort();
    found
}

#[test]
fn only_the_scan_screen_starts_the_camera_or_takes_its_pictures() {
    for needle in [".open_camera()", ".newest()", "reading::read("] {
        assert_eq!(naming(needle), ["nav/scan.rs"], "{needle}");
    }
    // The page's verdict names the viewfinder to withhold it.
    assert_eq!(naming("Top::Scan("), ["nav/scan.rs", "nav/withheld.rs"]);
}
