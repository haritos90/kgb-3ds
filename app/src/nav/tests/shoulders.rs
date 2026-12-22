//! L and R turn tabs alone, and search together.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ui::Label;
use ui::model::{Bottom, Held, Hint, Key, Tab, Top};

use super::{choose, files, on};
use crate::buttons::Buttons;
use crate::language;
use crate::nav::files::actions::Action;
use crate::nav::{Flow, Keys, LoneKeys, light};
use crate::tests::Bench;

const NONE: Buttons = Buttons::empty();
const BOTH: Buttons = Buttons::L_AND_R;
/// Frames of the loop, a sixtieth of a second apart.
const FRAME: Duration = Duration::from_millis(17);

/// One frame's pressed, held and released buttons.
type Pads = (Buttons, Buttons, Buttons);

/// What a frame left: the keyboard, and the touch screen.
#[derive(Debug, PartialEq)]
struct Seen {
    /// The text the keyboard opened with.
    asked: Option<String>,
    /// The tab the bottom screen drew, and what it lit.
    tab: Tab,
    lit: Option<Held>,
    /// A tab slide was asked.
    slid: bool,
}

/// The loop's key path: filter, navigation, screens.
struct Hands {
    lone: LoneKeys,
    start: Instant,
    frames: u32,
}

impl Hands {
    fn new() -> Hands {
        Hands { lone: LoneKeys::default(), start: Instant::now(), frames: 0 }
    }

    /// One frame, after the one before it.
    fn frame(&mut self, bench: &mut Bench, (down, held, up): Pads) -> Seen {
        self.frames += 1;
        let now = self.start + FRAME * self.frames;
        let (mut pressed, mut repeat) = (down, down);
        let filtered = self.lone.filter(&mut pressed, &mut repeat, (held, held), up, now);
        let keys = Keys::new(pressed, repeat, filtered.pad_edge, (held, 0), None).with_chord(filtered.is_chord);
        // A slide asked before this frame is not this frame's.
        bench.nav.take_turn();
        let is_input = !pressed.is_empty() || !repeat.is_empty() || filtered.is_chord;
        let asked = match is_input.then(|| bench.keys(&keys)) {
            Some(Flow::Type(input)) => Some(input.initial),
            _ => None,
        };
        let slid = bench.nav.take_turn().is_some();
        let lit = self.lone.held(held).map(Held::Key);
        let (_, bottom) = light(lit, bench.screens());
        Seen { asked, tab: bottom.tab, lit: bottom.held, slid }
    }

    fn run(&mut self, bench: &mut Bench, frames: &[Pads]) -> Vec<Seen> {
        frames.iter().map(|frame| self.frame(bench, *frame)).collect()
    }
}

/// L and R pressed together, as handed on.
pub(in crate::nav) fn together(bench: &mut Bench) -> Flow {
    let none = Buttons::empty();
    bench.keys(&Keys::new(none, none, none, (BOTH, 0), None).with_chord(true))
}

/// One order of L and R down, held, up.
struct Order {
    name: &'static str,
    /// The shoulder that goes down first, when they are apart.
    first: Key,
    frames: [Pads; 5],
}

fn orders() -> [Order; 3] {
    let (left, right) = (Buttons::L, Buttons::R);
    let hold = (NONE, BOTH, NONE);
    [
        Order {
            name: "L then R",
            first: Key::L,
            frames: [(left, left, NONE), (right, BOTH, NONE), hold, (NONE, right, left), (NONE, NONE, right)],
        },
        Order {
            name: "R then L",
            first: Key::R,
            frames: [(right, right, NONE), (left, BOTH, NONE), hold, (NONE, left, right), (NONE, NONE, left)],
        },
        Order {
            name: "together",
            first: Key::L,
            frames: [(BOTH, BOTH, NONE), hold, hold, (NONE, right, left), (NONE, NONE, right)],
        },
    ]
}

/// Every order opens the keyboard once, on `tab` throughout.
fn opens_on(mut start: impl FnMut(&str) -> Bench, tab: Tab) {
    for Order { name, first, frames } in orders() {
        let mut bench = start(name);
        let seen = Hands::new().run(&mut bench, &frames);
        let opened: Vec<usize> = (0..seen.len()).filter(|at| seen[*at].asked.is_some()).collect();
        let second = usize::from(name != "together");
        assert_eq!(opened, [second], "{name}: the keyboard opens as the second shoulder goes down");
        assert!(seen.iter().all(|shown| shown.tab == tab && !shown.slid), "{name}: {seen:?}");
        assert_eq!(bench.nav.tab, tab, "{name}");
        // A lone shoulder lights its neighbour; the second ends it.
        let lit_first = (name != "together").then_some(Held::Key(first));
        assert_eq!(seen[0].lit, lit_first, "{name}");
        assert!(seen[1..].iter().all(|shown| shown.lit.is_none()), "{name}: {seen:?}");
    }
}

#[test]
fn l_and_r_together_open_the_keyboard_on_titles_in_every_order() {
    opens_on(|name| on(&format!("shoulders-titles-{}", name.replace(' ', "-")), Tab::Titles), Tab::Titles);
}

#[test]
fn l_and_r_together_open_the_keyboard_on_files_in_every_order() {
    opens_on(|name| files(&format!("shoulders-files-{}", name.replace(' ', "-")), &["alpha.txt"]), Tab::Files);
}

#[test]
fn a_lone_shoulder_turns_one_tab_on_the_frame_it_lets_go() {
    for (key, bit, target) in [(Key::L, Buttons::L, Tab::Activity), (Key::R, Buttons::R, Tab::Files)] {
        let mut bench = on("shoulders-lone", Tab::Titles);
        let frames = [(bit, bit, NONE), (NONE, bit, NONE), (NONE, bit, NONE), (NONE, NONE, bit), (NONE, NONE, NONE)];
        let seen = Hands::new().run(&mut bench, &frames);
        let tabs: Vec<Tab> = seen.iter().map(|shown| shown.tab).collect();
        let turns: Vec<bool> = seen.iter().map(|shown| shown.slid).collect();
        assert_eq!(tabs, [Tab::Titles, Tab::Titles, Tab::Titles, target, target], "{key:?}");
        assert_eq!(turns, [false, false, false, true, false], "{key:?}: one turn, on the release");
        assert!(seen.iter().all(|shown| shown.asked.is_none()), "{key:?}");
        // The neighbour tab shows lit while the key is down.
        let lit: Vec<bool> = seen.iter().map(|shown| shown.lit == Some(Held::Key(key))).collect();
        assert_eq!(lit, [true, true, true, false, false], "{key:?}");
    }
}

#[test]
fn a_shoulder_held_past_the_limit_turns_nothing_and_a_late_second_one_does_not_chord() {
    let mut bench = on("shoulders-slow", Tab::Titles);
    let mut hands = Hands::new();
    hands.frame(&mut bench, (Buttons::L, Buttons::L, NONE));
    // Frames stand a second apart from here.
    hands.frames += 60;
    let late = hands.frame(&mut bench, (Buttons::R, BOTH, NONE));
    assert_eq!((late.asked, late.tab), (None, Tab::Titles));
    hands.frames += 1;
    let released = hands.run(&mut bench, &[(NONE, Buttons::R, Buttons::L), (NONE, NONE, Buttons::R)]);
    assert!(released.iter().all(|shown| shown.tab == Tab::Titles && shown.asked.is_none()));
}

/// Opens nothing and moves nothing, in every order, in `bench`.
fn does_nothing(name: &str, bench: &mut Bench) {
    let before = bench.screens().1;
    // The System menu shows live readings.
    let is_steady = bench.screens().1 == before;
    let (tab, at_menu) = (bench.nav.tab, bench.nav.system.is_at_menu());
    for Order { name: order, frames, .. } in orders() {
        let seen = Hands::new().run(bench, &frames);
        assert!(seen.iter().all(|shown| shown.asked.is_none() && !shown.slid), "{name}, {order}: {seen:?}");
        assert_eq!((bench.nav.tab, bench.nav.system.is_at_menu()), (tab, at_menu), "{name}, {order}");
        assert!(!is_steady || bench.screens().1 == before, "{name}, {order}: the touch screen changed");
    }
}

/// Files with the save-data shelf showing.
fn shelf(name: &str) -> Bench {
    let saves = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/app-unit").join(format!("{name}-saves"));
    std::fs::remove_dir_all(&saves).ok();
    std::fs::create_dir_all(&saves).unwrap();
    let mut bench = Bench::keeping_saves(name, saves);
    bench.tap(ui::model::Touch::Tab(Tab::Files));
    bench.screens();
    bench.press(Key::B);
    let (top, _) = bench.screens();
    let Top::Files(list) = top.body else { panic!("not the file list") };
    assert_eq!(list.crumbs, ["Storage"]);
    bench
}

#[test]
fn l_and_r_do_nothing_where_a_list_has_no_search() {
    for tab in [Tab::Home, Tab::Activity, Tab::System] {
        does_nothing(&format!("{tab:?}"), &mut on(&format!("shoulders-{tab:?}"), tab));
    }
    let mut bench = on("shoulders-settings", Tab::System);
    bench.press(Key::Down);
    bench.press(Key::A);
    does_nothing("a settings page", &mut bench);
    does_nothing("the storage shelf", &mut shelf("shoulders-shelf"));
}

#[test]
fn l_and_r_do_nothing_in_menus_questions_and_readers() {
    let mut bench = on("shoulders-view-titles", Tab::Titles);
    bench.press(Key::Y);
    does_nothing("the Titles View page", &mut bench);
    for (name, key) in [("the Files Options", Key::X), ("the Files View page", Key::Y)] {
        let mut bench = files("shoulders-menus", &["alpha.txt"]);
        bench.press(key);
        does_nothing(name, &mut bench);
    }
    let mut bench = files("shoulders-ask", &["alpha.txt"]);
    choose(&mut bench, "alpha.txt", Action::Delete);
    assert!(bench.screens().1.prompt.is_some());
    does_nothing("a question", &mut bench);
    assert!(bench.screens().1.prompt.is_some(), "the question stays");
    let mut bench = on("shoulders-notes", Tab::System);
    // Updates, Settings, Log, then the release notes.
    bench.press(Key::Down);
    bench.press(Key::Down);
    bench.press(Key::Down);
    bench.press(Key::A);
    assert!(bench.nav.notes.is_some());
    let size = bench.app.state.settings().reader;
    does_nothing("the release notes", &mut bench);
    assert!(bench.nav.notes.is_some());
    assert_eq!(bench.app.state.settings().reader, size, "the text keeps its size");
}

/// The bottom line's hint for L and R together.
fn chord_hint(bench: &mut Bench) -> Option<Hint> {
    let (top, _) = bench.screens();
    top.hints.into_iter().find(|hint| hint.keys.as_ref() == [Key::L, Key::R])
}

#[test]
fn the_bottom_line_names_the_chord_on_both_lists_and_nowhere_else() {
    let search = language::text(Label::ControlSearch);
    let mut titles = on("shoulders-hint-titles", Tab::Titles);
    assert_eq!(
        chord_hint(&mut titles).map(|hint| (hint.label.to_string(), hint.is_chord)),
        Some((search.to_string(), true))
    );
    titles.press(Key::Y);
    assert_eq!(chord_hint(&mut titles), None, "the View page lists only A and B");
    let mut listed = files("shoulders-hint-files", &["alpha.txt"]);
    assert_eq!(
        chord_hint(&mut listed).map(|hint| (hint.label.to_string(), hint.is_chord)),
        Some((search.to_string(), true))
    );
    listed.press(Key::X);
    assert_eq!(chord_hint(&mut listed), None, "Options lists only A and B");
    assert_eq!(chord_hint(&mut shelf("shoulders-hint-shelf")), None, "the shelf has nothing to search");
    // A search on show keeps the chord's hint beside B's.
    let mut searching = files("shoulders-hint-search", &["alpha.txt", "beta.txt"]);
    assert!(matches!(together(&mut searching), Flow::Type(_)));
    searching.nav.typed(&searching.app, Some("alp".into()));
    let (top, bottom) = searching.screens();
    let keys: Vec<Vec<Key>> = top.hints.iter().map(|hint| hint.keys.to_vec()).collect();
    assert!(keys.contains(&vec![Key::B]) && keys.contains(&vec![Key::L, Key::R]), "{keys:?}");
    assert!(matches!(bottom.body, Bottom::FilePanel(_)));
}
