//! Page and console input, joined as the loop does.

use std::time::Duration;

use server::state::{Ask as Watching, Watch};
use ui::model::BottomScreen;
use ui::screens::{Finger, Press, hit};

use super::*;
use crate::nav::LoneKeys;
use crate::period::KEY_HOLD_AFTER;
use crate::remote::{Console, Inputs, Read};

const NONE: Buttons = Buttons::empty();
const FRAME: Duration = Duration::from_millis(17);

/// The loop's input path: join, lone keys, follower, navigation.
struct Hands {
    inputs: Inputs,
    lone: LoneKeys,
    press: Press,
    now: Instant,
}

impl Hands {
    /// Nothing held, and page 1 watching.
    fn new(bench: &Bench) -> Hands {
        let ask = Watching { watcher: 1, since: 0, until: Instant::now() };
        assert!(matches!(bench.app.state.watch(ask, &|| true), Watch::Nothing));
        Hands { inputs: Inputs::default(), lone: LoneKeys::default(), press: Press::default(), now: Instant::now() }
    }

    /// One pass `after` the last, the console's keys as given.
    fn pass(&mut self, bench: &mut Bench, after: Duration, (down, held, up): (Buttons, Buttons, Buttons)) {
        self.now += after;
        let keys = Read { down, up, repeat: down, held };
        let console = Console { keys, finger: Finger::Up, stick: 0 };
        let mut joined = self.inputs.join(console, &bench.app.state, self.now, bench.nav.takes_presses());
        let Read { mut down, up, mut repeat, held } = joined.keys;
        let filtered = self.lone.filter(&mut down, &mut repeat, (held, joined.own), up, self.now);
        let touch = joined.touch(&mut self.press, Some(&bench.screens().1), self.now);
        let keys = Keys::new(down, repeat, filtered.pad_edge, (held, joined.stick), touch);
        bench.keys(&keys.with_chord(filtered.is_chord).by(joined.source));
    }

    /// `lines` from the page's browser, read in the next pass.
    fn page(&self, bench: &Bench, lines: &str) {
        bench.app.state.press(1, lines, self.now).unwrap();
    }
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

#[test]
fn a_key_a_page_holds_spoils_no_press_of_the_console() {
    let mut bench = listed("page-holds-key");
    bench.app.sd.mkdirs("/deep").unwrap();
    for name in ["/deep/a.txt", "/deep/b.txt"] {
        bench.app.sd.write_all(name, b"words").unwrap();
    }
    bench.nav.files.show("/deep/a.txt");
    assert!((0..100).any(|_| at_cursor(&mut bench) == "a.txt"), "listed");
    let mut hands = Hands::new(&bench);
    hands.page(&bench, "1 d L 0");
    hands.pass(&mut bench, FRAME, (NONE, NONE, NONE));
    let mut tap = |bench: &mut Bench, key: Buttons| {
        hands.pass(bench, FRAME, (key, key, NONE));
        hands.pass(bench, FRAME, (NONE, NONE, key));
        assert!(hands.inputs.holds(), "the page still holds L");
    };
    tap(&mut bench, Buttons::DPAD_DOWN);
    assert_eq!(at_cursor(&mut bench), "b.txt", "the D-pad steps");
    tap(&mut bench, Buttons::B);
    pump(&mut bench);
    assert_eq!(at_cursor(&mut bench), "deep", "B goes up");
    tap(&mut bench, Buttons::R);
    assert_eq!(bench.screens().1.tab, Tab::Music, "R turns the tab and opens no search");
}
