//! Page and console input, joined as the loop does.

use std::time::Duration;

use server::config::Settings;
use server::state::{Ask as Watching, PageKey, Watch};
use ui::model::BottomScreen;
use ui::screens::{Finger, Press, hit};

use super::*;
use crate::nav::{Filtered, LoneKeys};
use crate::period::KEY_HOLD_AFTER;
use crate::remote::{Console, Inputs, Read};

const NONE: Buttons = Buttons::empty();
const FRAME: Duration = Duration::from_millis(17);
/// More rows than any menu of System holds.
const ROWS_AT_MOST: usize = 30;

/// The loop's input path: join, lone keys, follower, navigation.
struct Hands {
    inputs: Inputs,
    lone: LoneKeys,
    press: Press,
    now: Instant,
    /// The last line `page_taps` sent.
    line: u32,
}

impl Hands {
    /// Nothing held, and page 1 watching.
    fn new(bench: &Bench) -> Hands {
        let ask = Watching { watcher: 1, since: 0, until: Instant::now() };
        assert!(matches!(bench.app.state.watch(ask, &|| true), Watch::Nothing));
        let (inputs, lone, press) = (Inputs::default(), LoneKeys::default(), Press::default());
        Hands { inputs, lone, press, now: Instant::now(), line: 0 }
    }

    /// One pass `after` the last, the console's keys as given.
    fn pass(&mut self, bench: &mut Bench, after: Duration, (down, held, up): (Buttons, Buttons, Buttons)) {
        self.now += after;
        let keys = Read { down, up, repeat: down, held };
        let console = Console { keys, finger: Finger::Up, stick: 0 };
        let mut joined = self.inputs.join(console, &bench.app.state, self.now, bench.nav.takes_presses());
        let Read { mut down, up, mut repeat, held } = joined.keys;
        let filtered = if bench.nav.takes_presses() {
            self.lone.forget();
            Filtered { is_chord: false, pad_edge: down }
        } else {
            self.lone.filter(&mut down, &mut repeat, (held, joined.own), up, self.now)
        };
        let touch = joined.touch(&mut self.press, Some(&bench.screens().1), self.now);
        let keys = Keys::new(down, repeat, filtered.pad_edge, (held, joined.stick), touch);
        bench.keys(&keys.with_chord(filtered.is_chord).by(joined.source));
    }

    /// The console's `key` pressed and let go.
    fn tap(&mut self, bench: &mut Bench, key: Buttons) {
        self.pass(bench, FRAME, (key, key, NONE));
        self.pass(bench, FRAME, (NONE, NONE, key));
    }

    /// The page presses every button and lets none go.
    fn page_holds_all(&mut self, bench: &mut Bench) {
        let lines: Vec<String> =
            (1..).zip(PageKey::ALL).map(|(seq, key)| format!("{seq} d {} 0", key.word())).collect();
        self.page(bench, &lines.join("\n"));
        self.pass(bench, FRAME, (NONE, NONE, NONE));
        assert!(self.inputs.holds());
    }

    /// `lines` from the page's browser, read in the next pass.
    fn page(&self, bench: &Bench, lines: &str) {
        bench.app.state.press(1, lines, self.now).unwrap();
    }

    /// The page's `key` pressed and let go.
    fn page_taps(&mut self, bench: &mut Bench, key: PageKey) {
        self.line += 2;
        self.page(bench, &format!("{} d {word} 0\n{} u {word} 0", self.line - 1, self.line, word = key.word()));
        for _ in ["down", "up"] {
            self.pass(bench, FRAME, (NONE, NONE, NONE));
        }
    }

    /// Whether the page's cursor finds `label`, going down.
    fn page_finds(&mut self, bench: &mut Bench, label: Label) -> bool {
        (0..ROWS_AT_MOST).any(|_| {
            self.page_taps(bench, PageKey::Down);
            menu_row(bench) == language::text(label)
        })
    }

    /// The page opens the row `label`.
    fn page_opens(&mut self, bench: &mut Bench, label: Label) {
        assert!(self.page_finds(bench, label), "no row {}", language::text(label));
        self.page_taps(bench, PageKey::A);
    }
}

/// The name of the open menu's row at the cursor.
fn menu_row(bench: &mut Bench) -> String {
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("not a menu") };
    menu.rows.cursor.map(|at| menu.rows.rows[at].name.clone()).expect("a cursor")
}

/// A point on the key typing `action`.
fn point_on(screen: &BottomScreen, action: KeyAction) -> (i32, i32) {
    let Bottom::Keyboard(board) = &screen.body else { panic!("not the keyboard") };
    let wanted = Some(Touch::Row(row_of(board, action)));
    let mut points = (0..240).step_by(3).flat_map(|y| (0..320).step_by(3).map(move |x| (x, y)));
    points.find(|(x, y)| hit(screen, language::locale(), *x, *y) == wanted).expect("a point on that key")
}

/// What a page's finger resting on Backspace leaves of `q`.
fn rested(bench: &mut Bench, console: (Buttons, Buttons, Buttons)) -> String {
    tap_char(bench, 'q');
    let (x, y) = point_on(&bench.screens().1, KeyAction::Backspace);
    let mut hands = Hands::new(bench);
    hands.page(bench, &format!("1 t {x} {y} 0"));
    hands.pass(bench, FRAME, (NONE, NONE, NONE));
    hands.pass(bench, KEY_HOLD_AFTER, console);
    text(bench)
}

#[test]
fn a_page_finger_resting_on_a_key_stays_the_pages() {
    let mut unseen = editing_in_nand("page-rest-nand", EditorKeys::Standard);
    let before = format!("q{}", text(&unseen));
    assert_eq!(rested(&mut unseen, (NONE, NONE, NONE)), before, "unseen text");
    assert!(refused(&unseen));
    let mut seen = editing("page-rest-card");
    let before = text(&seen);
    assert_eq!(rested(&mut seen, (NONE, NONE, NONE)), before, "it repeats in text the page sees");
    assert!(!refused(&seen));
}

#[test]
fn a_page_finger_takes_no_ride_on_the_consoles_press() {
    let mut bench = editing_in_nand("page-rest-ride", EditorKeys::Standard);
    let before = format!("q{}", text(&bench));
    assert_eq!(rested(&mut bench, (Buttons::ZL, Buttons::ZL, NONE)), before);
    assert!(!refused(&bench), "nor stops the console's press");
}

/// Files in `/deep`, the cursor on `a.txt` of two.
fn deep(name: &str) -> Bench {
    let mut bench = listed(name);
    bench.app.sd.mkdirs("/deep").unwrap();
    for name in ["/deep/a.txt", "/deep/b.txt"] {
        bench.app.sd.write_all(name, b"words").unwrap();
    }
    bench.nav.files.show("/deep/a.txt");
    assert!((0..100).any(|_| at_cursor(&mut bench) == "a.txt"), "listed");
    bench
}

#[test]
fn a_key_a_page_holds_spoils_no_press_of_the_console() {
    let mut bench = deep("page-holds-key");
    let mut hands = Hands::new(&bench);
    hands.page(&bench, "1 d L 0");
    hands.pass(&mut bench, FRAME, (NONE, NONE, NONE));
    hands.tap(&mut bench, Buttons::DPAD_DOWN);
    assert_eq!(at_cursor(&mut bench), "b.txt", "the D-pad steps");
    hands.tap(&mut bench, Buttons::B);
    pump(&mut bench);
    assert_eq!(at_cursor(&mut bench), "deep", "B goes up");
    hands.tap(&mut bench, Buttons::R);
    assert_eq!(bench.screens().1.tab, Tab::Music, "R turns the tab and opens no search");
    assert!(hands.inputs.holds(), "the page still holds L");
}

#[test]
fn a_page_that_holds_every_button_takes_none_from_the_console() {
    let mut bench = deep("page-holds-all");
    let mut hands = Hands::new(&bench);
    hands.page_holds_all(&mut bench);
    let before = at_cursor(&mut bench);
    hands.tap(&mut bench, Buttons::DPAD_DOWN);
    assert_ne!(at_cursor(&mut bench), before, "the D-pad steps");
    hands.tap(&mut bench, Buttons::B);
    pump(&mut bench);
    assert_eq!(at_cursor(&mut bench), "deep", "B goes up");
    hands.tap(&mut bench, Buttons::L);
    assert_eq!(bench.screens().1.tab, Tab::Titles, "L turns the tab");
    assert!(hands.inputs.holds() && !refused(&bench), "the page still holds them");
}

#[test]
fn a_page_that_holds_every_button_leaves_a_key_sequence_to_the_console() {
    let mut bench = on("page-holds-sequence", Tab::Home);
    let mut hands = Hands::new(&bench);
    hands.page_holds_all(&mut bench);
    let change = Change::SaveEdit { path: format!("/:ctrnand/title/{NOTE}"), is_replacing: false };
    let Gate::Shut(unlock) = Gate::of(&bench.app, change) else { panic!("a locked save asks for keys") };
    bench.nav.ask = Some(Ask::Unlock(unlock));
    let keys = shown_keys(&mut bench).expect("keys to press").keys;
    for (done, key) in keys.iter().enumerate() {
        assert_eq!(shown_keys(&mut bench).map(|shown| shown.done), Some(done), "{key:?}");
        hands.tap(&mut bench, Buttons::from(*key));
    }
    assert!(bench.nav.ask.is_none(), "every key counted once");
}

/// System's menu, with Debug options `is_debug`.
fn system(name: &str, is_debug: bool) -> (Bench, Hands) {
    let mut bench = Bench::new(name, Some(&Settings { is_debug, ..answered() }));
    bench.tap(Touch::Tab(Tab::System));
    let hands = Hands::new(&bench);
    (bench, hands)
}

#[test]
fn the_debug_row_is_there_with_the_debug_options_alone() {
    let debug = Label::MenuDebug;
    for is_debug in [true, false] {
        let (mut bench, mut hands) = system("page-debug-row", is_debug);
        assert_eq!(hands.page_finds(&mut bench, debug), is_debug, "a page's keys");
        let is_found = (0..ROWS_AT_MOST).any(|_| {
            hands.tap(&mut bench, Buttons::DPAD_DOWN);
            menu_row(&mut bench) == language::text(debug)
        });
        assert_eq!(is_found, is_debug, "the console's keys");
    }
}

#[test]
fn a_page_opens_the_test_crash_from_its_row_but_crashes_nothing() {
    let (mut bench, mut hands) = system("page-test-crash", true);
    hands.page_opens(&mut bench, Label::MenuDebug);
    hands.page_opens(&mut bench, Label::DebugRowTestCrash);
    for key in [PageKey::A, PageKey::Y] {
        pass_guard(&mut bench);
        hands.page_taps(&mut bench, key);
        assert!(refused(&bench) && matches!(bench.nav.ask, Some(Ask::TestCrash)), "{key:?}");
    }
    for key in [Key::A, Key::Y] {
        tapped_from_page(&mut bench, Touch::Key(key));
        assert!(refused(&bench) && matches!(bench.nav.ask, Some(Ask::TestCrash)), "a finger on {key:?}");
    }
    hands.page_taps(&mut bench, PageKey::B);
    assert!(bench.nav.ask.is_none() && !refused(&bench), "Cancel is the page's");
}
