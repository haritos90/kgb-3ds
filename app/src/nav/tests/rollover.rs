//! D-pad rollover into acting buttons across lists.

use std::time::{Duration, Instant};

use server::config::Filter;
use server::music::player::Status;
use server::paths;
use server::platform::Media;
use ui::Label;
use ui::model::{Bottom, Held, Key, Tab, TitleLine, Top, Touch};
use ui::screens::Press;

use super::{at_cursor, files, listed, on, select};
use crate::buttons::Buttons;
use crate::language;
use crate::nav::code::tests::{pinned, serving};
use crate::nav::{Flow, Keys, LoneKeys, light};
use crate::tests::{Bench, settled, wav};
use crate::whole::FsExt;

const NONE: Buttons = Buttons::empty();
/// Frames of the loop, a sixtieth of a second apart.
const FRAME: Duration = Duration::from_millis(17);
const FIRST_TITLE: u64 = 0x0004_0000_0001_0000;
const SECOND_TITLE: u64 = 0x0004_0000_0002_0000;

/// One frame's pressed, held and released buttons.
type Pads = (Buttons, Buttons, Buttons);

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

    /// Runs one frame through `LoneKeys` and `Nav`.
    fn step(&mut self, bench: &mut Bench, (down, held, up): Pads) -> (Option<Held>, Option<Flow>) {
        self.frames += 1;
        let now = self.start + FRAME * self.frames;
        let (mut pressed, mut repeat) = (down, down);
        bench.nav.drop_presses(&mut self.lone, &mut Press::default());
        let filtered = self.lone.filter(&mut pressed, &mut repeat, (held, held), up, now);
        let keys = Keys::new(pressed, repeat, filtered.pad_edge, (held, 0), None).with_chord(filtered.is_chord);
        let flow = (!pressed.is_empty() || !repeat.is_empty() || filtered.is_chord).then(|| bench.keys(&keys));
        let lit = self.lone.held(held).map(Held::Key);
        (light(lit, bench.screens()).1.held, flow)
    }

    fn run(&mut self, bench: &mut Bench, frames: &[Pads]) -> Vec<Option<Held>> {
        frames.iter().map(|frame| self.step(bench, *frame).0).collect()
    }

    fn flows(&mut self, bench: &mut Bench, frames: &[Pads]) -> Vec<Flow> {
        frames.iter().filter_map(|frame| self.step(bench, *frame).1).collect()
    }
}

/// D-pad down, then `act`; lifts `act` or `dir` first.
fn rollover(dir: Buttons, act: Buttons, lift_act_first: bool) -> [Pads; 4] {
    let both = dir | act;
    if lift_act_first {
        [(dir, dir, NONE), (act, both, NONE), (NONE, dir, act), (NONE, NONE, dir)]
    } else {
        [(dir, dir, NONE), (act, both, NONE), (NONE, act, dir), (NONE, NONE, act)]
    }
}

/// Files with subfolders and files inside them.
fn folders(name: &str, paths: &[&str]) -> Bench {
    let mut bench = on(name, Tab::Home);
    for path in paths {
        let full = format!("/{path}");
        bench.app.sd.mkdirs(paths::parent(&full)).unwrap();
        bench.app.sd.write_all(&full, b"data").unwrap();
    }
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    bench
}

/// The breadcrumb trail on the Files or Music list.
fn crumbs(bench: &mut Bench) -> Vec<String> {
    let Top::Files(list) = bench.screens().0.body else { panic!("not a file list") };
    list.crumbs
}

/// The Files rows with their mark flags.
fn marked(bench: &mut Bench) -> Vec<(String, bool)> {
    let Top::Files(list) = bench.screens().0.body else { panic!("not the file list") };
    list.rows.rows.into_iter().map(|row| (row.name, row.is_marked)).collect()
}

/// The Music tab with firmware and `songs`, already read.
fn music(name: &str, songs: &[&str]) -> Bench {
    let mut bench = on(name, Tab::Home);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    for song in songs {
        let path = format!("/music/{song}");
        bench.app.sd.mkdirs(paths::parent(&path)).unwrap();
        bench.app.sd.write_all(&path, &wav()).unwrap();
    }
    for _ in 0..3 {
        bench.nav.tick(&bench.app, true);
    }
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();
    bench
}

/// The Titles rows' names, skipping section headings.
fn title_rows(bench: &mut Bench) -> Vec<String> {
    let Top::Titles(list) = bench.screens().0.body else { panic!("not the title list") };
    list.rows
        .rows
        .into_iter()
        .filter_map(|line| match line {
            TitleLine::Title(row) => Some(row.name),
            TitleLine::Section { .. } => None,
        })
        .collect()
}

#[test]
fn files_up_and_a_rollover_opens_the_folder_above_in_either_release_order() {
    for lift_act_first in [false, true] {
        let name = if lift_act_first { "rollover-files-up-a-first" } else { "rollover-files-up-dir-first" };
        let mut bench = folders(name, &["alpha/a.txt", "alpha/b.txt", "beta/c.txt"]);
        select(&mut bench, "beta");
        let frames = rollover(Buttons::DPAD_UP, Buttons::A, lift_act_first);
        let lit = Hands::new().run(&mut bench, &frames);
        assert_eq!(lit[0], Some(Held::Key(Key::Up)));
        assert_eq!(lit[1], Some(Held::Key(Key::A)));
        assert_eq!(crumbs(&mut bench).last().map(String::as_str), Some("alpha"));
        assert_eq!(listed(&mut bench), ["a.txt", "b.txt"]);
        assert_eq!(at_cursor(&mut bench), "a.txt", "releasing Up never moves inside alpha");
    }
}

#[test]
fn files_down_and_a_rollover_opens_the_folder_below() {
    let mut bench = folders("rollover-files-down", &["alpha/a.txt", "beta/c.txt", "beta/d.txt"]);
    select(&mut bench, "alpha");
    Hands::new().run(&mut bench, &rollover(Buttons::DPAD_DOWN, Buttons::A, true));
    assert_eq!(crumbs(&mut bench).last().map(String::as_str), Some("beta"));
    assert_eq!(listed(&mut bench), ["c.txt", "d.txt"]);
    assert_eq!(at_cursor(&mut bench), "c.txt", "releasing Down never steps inside beta");
}

#[test]
fn files_rollover_acts_with_options_select_and_view_and_ignores_a_late_dpad() {
    // Up + X opens Options for the row above.
    let mut bench = files("rollover-files-options", &["alpha.txt", "beta.txt"]);
    select(&mut bench, "beta.txt");
    Hands::new().run(&mut bench, &rollover(Buttons::DPAD_UP, Buttons::X, true));
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not Options") };
    assert_eq!(grid.title, language::string(Label::HeadOptions));
    assert_eq!(grid.note, "alpha.txt");

    // Down + Select marks the row below.
    let mut bench = files("rollover-files-select", &["alpha.txt", "beta.txt"]);
    select(&mut bench, "alpha.txt");
    Hands::new().run(&mut bench, &rollover(Buttons::DPAD_DOWN, Buttons::SELECT, true));
    assert_eq!(marked(&mut bench), [("3ds".into(), false), ("alpha.txt".into(), false), ("beta.txt".into(), true)]);

    // Down + Y steps below, then opens View.
    let mut bench = files("rollover-files-view", &["alpha.txt", "beta.txt"]);
    select(&mut bench, "alpha.txt");
    Hands::new().run(&mut bench, &rollover(Buttons::DPAD_DOWN, Buttons::Y, false));
    assert_eq!(at_cursor(&mut bench), "beta.txt");
    let Bottom::Grid(grid) = bench.screens().1.body else { panic!("not View") };
    assert_eq!(grid.title, language::string(Label::HeadView));

    // A held before Up never shifts the target folder.
    let mut bench = folders("rollover-files-a-first", &["alpha/a.txt", "beta/c.txt"]);
    select(&mut bench, "beta");
    let both = Buttons::A | Buttons::DPAD_UP;
    let frames = [(Buttons::A, Buttons::A, NONE), (Buttons::DPAD_UP, both, NONE), (NONE, Buttons::DPAD_UP, Buttons::A)];
    Hands::new().run(&mut bench, &frames);
    assert_eq!(crumbs(&mut bench).last().map(String::as_str), Some("beta"));
}

#[test]
fn music_rollover_opens_the_neighbouring_folder_and_plays_the_neighbouring_song() {
    let mut bench = music("rollover-music", &["AlbumA/a.wav", "AlbumB/b.wav", "one.wav", "two.wav"]);
    assert_eq!(listed(&mut bench), ["AlbumA", "AlbumB", "one", "two"]);
    let mut hands = Hands::new();

    // From AlbumB, Up + A opens AlbumA.
    bench.press(Key::Down);
    assert_eq!(at_cursor(&mut bench), "AlbumB");
    hands.run(&mut bench, &rollover(Buttons::DPAD_UP, Buttons::A, true));
    bench.screens();
    assert_eq!(crumbs(&mut bench).last().map(String::as_str), Some("AlbumA"));
    assert_eq!(listed(&mut bench), ["a"]);

    // Back to root on AlbumA: Down + A opens AlbumB.
    bench.press(Key::B);
    bench.screens();
    assert_eq!(at_cursor(&mut bench), "AlbumA");
    hands.run(&mut bench, &rollover(Buttons::DPAD_DOWN, Buttons::A, false));
    bench.screens();
    assert_eq!(crumbs(&mut bench).last().map(String::as_str), Some("AlbumB"));
    assert_eq!(listed(&mut bench), ["b"]);

    // Back at root on "one": Down + A plays "two".
    bench.press(Key::B);
    bench.screens();
    select(&mut bench, "one");
    hands.run(&mut bench, &rollover(Buttons::DPAD_DOWN, Buttons::A, true));
    settled(&bench.app);
    let view = bench.app.music.view();
    assert_eq!(view.status, Status::Playing);
    let now = view.tracks.as_ref().and_then(|tracks| tracks.get(view.now?)).map(|track| track.path.as_str());
    assert_eq!(now, Some("/music/two.wav"));
    bench.app.music.quit();
}

#[test]
fn titles_rollover_opens_options_and_properties_for_the_neighbouring_row() {
    let mut bench = on("rollover-titles", Tab::Home);
    bench.list_titles([FIRST_TITLE, SECOND_TITLE], Media::Sd);
    bench.tap(Touch::Tab(Tab::Titles));
    let names = title_rows(&mut bench);
    assert_eq!(names.len(), 2, "{names:?}");
    let (first, second) = (names[0].clone(), names[1].clone());
    let mut hands = Hands::new();

    // Cursor on second: Up + A opens Options for first.
    bench.press(Key::Down);
    hands.run(&mut bench, &rollover(Buttons::DPAD_UP, Buttons::A, true));
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("not Options") };
    assert_eq!(menu.title, first);

    // Back on first: Down + A opens Options for second.
    bench.press(Key::B);
    hands.run(&mut bench, &rollover(Buttons::DPAD_DOWN, Buttons::A, false));
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("not Options") };
    assert_eq!(menu.title, second);

    // Back on second: Up + X opens Properties for first.
    bench.press(Key::B);
    hands.run(&mut bench, &rollover(Buttons::DPAD_UP, Buttons::X, true));
    let Bottom::Pager(pager) = bench.screens().1.body else { panic!("not Properties") };
    assert_eq!(pager.name, first);

    // Diagonal Up + Right + A never switches filter.
    bench.press(Key::B);
    assert_eq!(bench.nav.titles.view().filter, Filter::All);
    let diag = Buttons::DPAD_UP | Buttons::DPAD_RIGHT;
    let frames = [
        (Buttons::DPAD_UP, Buttons::DPAD_UP, NONE),
        (Buttons::DPAD_RIGHT, diag, NONE),
        (Buttons::A, diag | Buttons::A, NONE),
        (NONE, diag, Buttons::A),
        (NONE, NONE, diag),
    ];
    hands.run(&mut bench, &frames);
    assert_eq!(bench.nav.titles.view().filter, Filter::All);
    let Bottom::Menu(menu) = bench.screens().1.body else { panic!("not Options") };
    assert_eq!(menu.title, first);
}

#[test]
fn qr_rollover_closes_the_code_without_leaking_onto_home() {
    let (mut bench, _) = serving("rollover-qr", &pinned());
    bench.view.status.has_wifi = true;
    let mut hands = Hands::new();

    // A bare D-pad tap leaves the QR code open.
    bench.press(Key::X);
    assert!(bench.nav.qr.is_some());
    hands.run(&mut bench, &[(Buttons::DPAD_UP, Buttons::DPAD_UP, NONE), (NONE, NONE, Buttons::DPAD_UP)]);
    assert!(bench.nav.qr.is_some(), "bare D-pad keeps QR open");

    // Rolling D-pad into any acting button only closes QR.
    for act in [Buttons::A, Buttons::SELECT, Buttons::X, Buttons::Y] {
        for lift_act_first in [true, false] {
            if bench.nav.qr.is_none() {
                bench.press(Key::X);
            }
            assert!(bench.nav.qr.is_some());
            let flows = hands.flows(&mut bench, &rollover(Buttons::DPAD_UP, act, lift_act_first));
            assert!(bench.nav.qr.is_none(), "{act:?} should close QR");
            assert!(bench.app.should_serve && bench.app.server.is_some(), "{act:?}: server stays on");
            assert!(bench.nav.ask.is_none(), "{act:?}: no prompt opened");
            assert!(flows.iter().all(|flow| matches!(flow, Flow::Stay)), "{act:?}: leaked past QR");
        }
    }

    // Same-frame D-pad + A also only closes QR.
    bench.press(Key::X);
    let both = Buttons::DPAD_UP | Buttons::A;
    let same_frame = [(both, both, NONE), (NONE, Buttons::DPAD_UP, Buttons::A), (NONE, NONE, Buttons::DPAD_UP)];
    let flows = hands.flows(&mut bench, &same_frame);
    assert!(bench.nav.qr.is_none());
    assert!(bench.app.should_serve && bench.app.server.is_some());
    assert!(flows.iter().all(|flow| matches!(flow, Flow::Stay)));
}
