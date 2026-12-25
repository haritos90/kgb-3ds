//! What reaches the glass: whole screens, slides, fades.

mod arriving;
mod cover;
mod strips;

use std::sync::Arc;

use server::config::Settings;
use server::mirror::{self, ConsoleOnly, Header, Readout, Target, Withheld, decode};
use server::period::{BUSY_PICTURE_PACE, PICTURE_PACE, WATCHER_SILENCE};
use server::state::{Ask, Job, JobEnd, Kind, Reach, Subject, Watch};
use ui::model::Key;
use ui::slide::{Slide, Turn};

use super::*;
use crate::tests::glass::{Recorder, Shown, digest};
use crate::tests::{Bench, answered};

/// Frames in the test's slide.
const SLIDE_FRAMES: u32 = 3;

/// All of `canvas`, shown on `side` in one run.
fn whole(side: Side, canvas: &Canvas) -> Shown {
    Shown { side, runs: 1, pixels: canvas.pixels().len(), digest: digest(&[(0, canvas.pixels())]) }
}

/// What a bench shows before and after one tab change.
struct Scenes {
    first: (TopScreen, BottomScreen),
    turn: Turn,
    second: (TopScreen, BottomScreen),
}

impl Scenes {
    fn of(name: &str) -> Scenes {
        let mut bench = Bench::new(name, Some(&answered()));
        let first = bench.screens();
        bench.press(Key::R);
        let turn = bench.nav.take_turn().expect("a tab change");
        Scenes { first, turn, second: bench.screens() }
    }

    /// The calls these pictures make: boot, show, slide, fade.
    fn presents(&self, between: &mut dyn FnMut(&mut Screens)) -> Vec<Vec<Shown>> {
        let (glass, mut screens) = (Recorder::default(), Screens::default());
        let mut calls = Vec::new();
        let mut look = |screens: &mut Screens, glass: &Recorder, calls: &mut Vec<Vec<Shown>>| {
            between(screens);
            calls.push(glass.take());
        };
        screens.boot(&glass, false);
        look(&mut screens, &glass, &mut calls);
        let (top, bottom) = self.first.clone();
        screens.show(&glass, top.clone(), bottom.clone());
        look(&mut screens, &glass, &mut calls);
        screens.show(&glass, top, bottom);
        look(&mut screens, &glass, &mut calls);
        screens.slide(Slide::after(self.turn, SLIDE_FRAMES, true));
        let (top, bottom) = self.second.clone();
        screens.show(&glass, top, bottom);
        look(&mut screens, &glass, &mut calls);
        // Two steps, then the third settles.
        for _ in 0..SLIDE_FRAMES {
            screens.step(&glass, false);
            look(&mut screens, &glass, &mut calls);
        }
        screens.dim(&glass, 128);
        look(&mut screens, &glass, &mut calls);
        calls
    }
}

#[test]
fn the_glass_gets_whole_screens_slides_and_fades_as_drawn() {
    let mut canvases = Vec::new();
    let calls = Scenes::of("screen-presents").presents(&mut |screens| {
        canvases.push((whole(Side::Top, &screens.top), whole(Side::Bottom, &screens.bottom)));
    });
    let both = |at: usize| vec![canvases[at].0, canvases[at].1];
    assert_eq!(calls[0], both(0), "boot draws both");
    assert_eq!(calls[1], both(1), "the first frame draws both");
    assert_eq!(calls[2], [], "an unchanged frame shows nothing");
    assert_eq!(calls[3], [], "a sliding frame draws unseen");
    let settled = 3 + SLIDE_FRAMES as usize;
    for (step, call) in calls[4..settled].iter().enumerate() {
        let sides: Vec<Side> = call.iter().map(|shown| shown.side).collect();
        assert_eq!(sides, [Side::Top, Side::Bottom], "slide step {step}");
        assert!(call.iter().all(|shown| shown.runs > 1), "slide step {step} mixes old and new");
    }
    assert_eq!(calls[settled], both(settled), "the slide settles whole");
    let faded = calls.last().unwrap();
    assert_eq!(*faded, both(canvases.len() - 1), "a fade shows both darkened");
    assert_ne!(faded[0].digest, calls[settled][0].digest);
}

/// Screens drawn as while a page may watch.
fn judging() -> Screens {
    let mut screens = Screens::default();
    screens.withhold(Some(Withheld::default()));
    screens
}

/// A state a page watches; its keyframe is asked.
fn watched(state: &Arc<State>) {
    let ask = Ask { watcher: 1, since: 0, until: state.now() };
    assert!(matches!(state.watch(ask, &|| true), Watch::Nothing));
}

/// The top canvas as pages get it, its PIN covered.
fn covered(screens: &Screens) -> Vec<u16> {
    let mut top = screens.top.pixels().to_vec();
    if let Some(cover) = &screens.cover {
        cover.paint(&mut top, mirror::TOP.h);
    }
    top
}

/// Both screens as a watching page holds them.
struct Page {
    watcher: u32,
    top: Vec<u16>,
    bottom: Vec<u16>,
}

impl Page {
    fn new() -> Page {
        Page { watcher: 1, top: vec![0; mirror::TOP.pixels()], bottom: vec![0; mirror::BOTTOM.pixels()] }
    }

    /// Reads the answer since `since`; whether it shows `screens`, covered.
    fn read(&mut self, state: &Arc<State>, since: u32, screens: &Screens) -> (Header, bool) {
        self.ask(state, since, screens).expect("no picture")
    }

    /// The same, or none while no picture can go.
    fn ask(&mut self, state: &Arc<State>, since: u32, screens: &Screens) -> Option<(Header, bool)> {
        let ask = Ask { watcher: self.watcher, since, until: state.now() };
        let Watch::Answer(answer) = state.watch(ask, &|| true) else { return None };
        let target = Target { shape: mirror::TOP, pixels: &mut self.top };
        let header =
            decode(&answer.to_vec(), target, Target { shape: mirror::BOTTOM, pixels: &mut self.bottom }).unwrap();
        Some((header, self.top == covered(screens) && self.bottom == screens.bottom.pixels()))
    }
}

const DARK: Seen = Seen {
    withheld: Withheld { top: false, bottom: false },
    is_dark: true,
    is_closing: false,
    console_only: ConsoleOnly::None,
};

#[test]
fn never_watched_holds_0_bytes_publishes_nothing_and_changes_no_frame() {
    let state = State::new(Settings::default());
    // One bench: Home counts seconds, so two would differ.
    let scenes = Scenes::of("screen-published");
    let plain = scenes.presents(&mut |_| {});
    let published = scenes.presents(&mut |screens| {
        screens.publish(&state, DARK, Instant::now(), true);
        assert_eq!(screens.held_bytes(), 0);
    });
    assert_eq!(plain, published);
    assert!(!state.keeps_pictures() && state.picture_bytes() == 0);
}

#[test]
fn dark_screens_draw_for_a_page_and_show_nothing() {
    let mut bench = Bench::new("screen-dark", Some(&answered()));
    let (glass, mut screens, state) = (Recorder::default(), judging(), bench.app.state.clone());
    watched(&state);
    screens.set_unseen(true);
    let (top, bottom) = bench.screens();
    screens.show(&glass, top, bottom);
    let start = Instant::now();
    screens.publish(&state, DARK, start, false);
    let mut page = Page::new();
    let (header, is_same) = page.read(&state, 0, &screens);
    assert!(header.flags.is_keyframe && header.flags.marks.is_dark && is_same);
    bench.press(Key::R);
    screens.slide(Slide::after(bench.nav.take_turn().expect("a tab change"), SLIDE_FRAMES, true));
    assert!(screens.sliding.is_none(), "no slide while dark");
    let (top, bottom) = bench.screens();
    screens.show(&glass, top, bottom);
    screens.step(&glass, false);
    assert_eq!(glass.take(), [], "nothing reached the glass");
    screens.publish(&state, DARK, start + PICTURE_PACE, false);
    let (header, is_same) = page.read(&state, 1, &screens);
    assert_eq!((header.number, header.slide, is_same), (2, mirror::Slide::Right, true));
}

#[test]
fn screens_lit_again_show_what_was_drawn_in_the_dark() {
    let mut bench = Bench::new("screen-relit", Some(&answered()));
    let (glass, mut screens) = (Recorder::default(), judging());
    screens.set_unseen(true);
    let (top, bottom) = bench.screens();
    screens.show(&glass, top.clone(), bottom.clone());
    assert_eq!(glass.take(), [], "nothing reached the glass");
    screens.set_unseen(false);
    // Nothing changed since, yet the glass never got it.
    screens.show(&glass, top, bottom);
    assert_eq!(glass.take(), [whole(Side::Top, &screens.top), whole(Side::Bottom, &screens.bottom)]);
}

#[test]
fn a_faded_picture_is_never_sent_and_memory_goes_with_the_page() {
    let mut bench = Bench::new("screen-faded", Some(&answered()));
    let (glass, mut screens, state) = (Recorder::default(), judging(), bench.app.state.clone());
    let (top, bottom) = bench.screens();
    screens.show(&glass, top.clone(), bottom.clone());
    screens.dim(&glass, 100);
    watched(&state);
    let start = Instant::now();
    screens.publish(&state, DARK, start, false);
    assert_eq!(state.picture_bytes(), 0, "no picture of a fade");
    screens.set_unseen(true);
    screens.show(&glass, top, bottom);
    screens.publish(&state, DARK, start, false);
    assert!(Page::new().read(&state, 0, &screens).1);
    assert!(screens.held_bytes() > mirror::TOP.pixels() * 2);
    let later = Instant::now() + WATCHER_SILENCE;
    screens.publish(&state, DARK, later, false);
    screens.publish(&state, DARK, later, false);
    assert_eq!((screens.held_bytes(), state.picture_bytes()), (0, 0));
}

#[test]
fn a_withheld_screen_reaches_the_page_as_its_flag_alone() {
    let mut bench = Bench::new("screen-withheld", Some(&answered()));
    let (glass, mut screens, state) = (Recorder::default(), judging(), bench.app.state.clone());
    watched(&state);
    let (top, bottom) = bench.screens();
    screens.withhold(Some(Withheld { top: true, bottom: false }));
    screens.show(&glass, top, bottom);
    let start = Instant::now();
    screens.publish(&state, Seen::default(), start, false);
    let mut page = Page::new();
    let (header, _) = page.read(&state, 0, &screens);
    assert_eq!(header.flags.marks.withheld, Withheld { top: true, bottom: false });
    assert!(page.top.iter().all(|pixel| *pixel == 0) && page.bottom == screens.bottom.pixels());
    screens.withhold(Some(Withheld::default()));
    screens.publish(&state, Seen::default(), start + PICTURE_PACE, false);
    let (header, is_same) = page.read(&state, 1, &screens);
    assert!(header.flags.marks.withheld == Withheld::default() && is_same, "back whole once sent");
}

#[test]
fn with_debug_options_on_pictures_carry_times_and_sizes() {
    let mut bench = Bench::new("screen-readout", Some(&answered()));
    let (glass, mut screens, state) = (Recorder::default(), judging(), bench.app.state.clone());
    state.change_settings(|settings| settings.is_debug = true);
    watched(&state);
    let (top, bottom) = bench.screens();
    screens.show(&glass, top, bottom);
    let start = Instant::now();
    screens.publish(&state, Seen::default(), start, false);
    let mut page = Page::new();
    let readout = page.read(&state, 0, &screens).0.readout.expect("a readout");
    let whole = |shape, pixels: &[u16]| {
        let mut out = Vec::new();
        mirror::encode_whole(shape, pixels, &mut out);
        u32::try_from(out.len()).unwrap()
    };
    let sizes = (whole(mirror::TOP, &covered(&screens)), whole(mirror::BOTTOM, screens.bottom.pixels()));
    assert_eq!((readout.top_bytes, readout.bottom_bytes), sizes);
    assert!(readout.draw_us > 0 && readout.encode_us > 0 && readout.compare_us == 0, "{readout:?}");
    bench.press(Key::R);
    let (top, bottom) = bench.screens();
    screens.show(&glass, top, bottom);
    screens.publish(&state, Seen::default(), start + PICTURE_PACE, false);
    let drawn = page.read(&state, 1, &screens).0.readout.expect("a readout");
    assert!(drawn.compare_us > 0 && drawn.top_bytes > 0, "{drawn:?}");
    let (top, bottom) = bench.screens();
    screens.show(&glass, top, bottom);
    screens.publish(&state, DARK, start + PICTURE_PACE * 2, true);
    let readout = page.read(&state, 2, &screens).0.readout.expect("a readout");
    let undrawn = Readout { draw_us: drawn.draw_us, ..Readout::default() };
    assert_eq!(readout, undrawn, "nothing drawn, compared or coded");
    state.change_settings(|settings| settings.is_debug = false);
    // Another page: this one had its keyframe a moment ago.
    let mut other = Page { watcher: 2, ..Page::new() };
    assert_eq!(other.read(&state, 0, &screens).0.readout, None, "only with Debug options");
}

#[test]
fn canvases_drawn_before_the_pin_was_switched_are_drawn_again() {
    let mut bench = Bench::new("screen-pin", Some(&answered()));
    let (glass, mut screens, state) = (Recorder::default(), judging(), bench.app.state.clone());
    watched(&state);
    screens.set_unseen(true);
    let (top, bottom) = bench.screens();
    screens.show(&glass, top.clone(), bottom.clone());
    let start = Instant::now();
    screens.publish(&state, DARK, start, false);
    assert!(Page::new().read(&state, 0, &screens).1);
    // A frame drawn just before the PIN is switched.
    bench.press(Key::R);
    let (top, bottom) = bench.screens();
    screens.show(&glass, top.clone(), bottom.clone());
    state.edit_settings(|settings| settings.is_pin_enabled = !settings.is_pin_enabled);
    screens.publish(&state, DARK, start + PICTURE_PACE, false);
    assert!(!screens.holds_pictures(), "both screens are drawn again");
    let ask = Ask { watcher: 2, since: 0, until: Instant::now() };
    assert!(matches!(state.watch(ask, &|| true), Watch::Nothing), "nothing drawn before reaches a page");
    assert!(matches!(state.watch(Ask { watcher: 1, since: 1, ..ask }, &|| true), Watch::Nothing));
    screens.show(&glass, top, bottom);
    screens.publish(&state, DARK, start + PICTURE_PACE * 2, false);
    let (header, is_same) = Page { watcher: 2, ..Page::new() }.read(&state, 0, &screens);
    assert!(header.flags.is_keyframe && header.number == 2 && is_same);
}

#[test]
fn once_the_last_page_leaves_0_bytes_are_held_and_nothing_is_drawn_for_pages() {
    let mut bench = Bench::new("screen-left", Some(&answered()));
    let (glass, mut screens, state) = (Recorder::default(), judging(), bench.app.state.clone());
    watched(&state);
    screens.set_unseen(true);
    let (top, bottom) = bench.screens();
    screens.show(&glass, top, bottom);
    let start = Instant::now();
    screens.publish(&state, DARK, start, false);
    assert!(Page::new().read(&state, 0, &screens).1 && screens.held_bytes() > 0);
    state.leave(1);
    assert_eq!(state.picture_bytes(), 0, "the server's at once");
    assert_eq!(crate::mirror::drawing(false, false, state.is_watched()), crate::mirror::Drawing::Nothing);
    for frame in 1..=3 {
        screens.publish(&state, DARK, start + PICTURE_PACE * frame, false);
        assert_eq!((screens.held_bytes(), state.picture_bytes()), (0, 0), "the app's on its next frame");
    }
}

/// A screen's most span bytes: every pixel a literal.
fn most_coded(shape: mirror::Shape) -> usize {
    shape.w * (mirror::SPAN_HEAD_BYTES + shape.h * 2 + shape.h.div_ceil(128))
}

#[test]
fn the_app_holds_at_most_its_shadow_and_twice_the_worst_picture() {
    let mut bench = Bench::new("screen-noise", Some(&answered()));
    let (glass, mut screens, state) = (Recorder::default(), judging(), bench.app.state.clone());
    watched(&state);
    screens.set_unseen(true);
    let (top, bottom) = bench.screens();
    screens.show(&glass, top, bottom);
    // Noise has no runs: the largest a picture codes to.
    let noise = |count: usize| -> Vec<u16> { (0..count).map(|at| (at as u16).wrapping_mul(40503)).collect() };
    screens.top.blit(0, 0, mirror::TOP.w as i32, &noise(mirror::TOP.pixels()));
    screens.bottom.blit(0, 0, mirror::BOTTOM.w as i32, &noise(mirror::BOTTOM.pixels()));
    screens.publish(&state, DARK, Instant::now(), false);
    let shadow = (mirror::TOP.pixels() + mirror::BOTTOM.pixels()) * 2;
    let worst = most_coded(mirror::TOP) + most_coded(mirror::BOTTOM);
    let held = screens.held_bytes();
    assert!(held >= shadow + worst, "the picture was the worst: {held}");
    // Columns, and coding buffers grown by doubling.
    assert!(held <= shadow + mirror::TOP.w * 2 + worst * 2, "{held}");
}

#[test]
fn a_page_watching_home_gets_each_change_with_the_pin_still_covered() {
    let mut bench = Bench::new("screen-covered", Some(&answered()));
    let (glass, mut screens, state) = (Recorder::default(), judging(), bench.app.state.clone());
    watched(&state);
    let (top, bottom) = bench.screens();
    assert!(matches!(&top.body, Top::Home(home) if home.pin.is_some()), "{:?}", top.body);
    screens.show(&glass, top, bottom);
    let start = Instant::now();
    screens.publish(&state, Seen::default(), start, false);
    let mut page = Page::new();
    let (header, is_same) = page.read(&state, 0, &screens);
    assert!(header.flags.is_keyframe && is_same && page.top != screens.top.pixels(), "the keyframe comes covered");
    for (at, change) in (1..).zip([[192, 168, 1, 20], [192, 168, 1, 31]]) {
        state.seen(change.into());
        let (top, bottom) = bench.screens();
        screens.show(&glass, top, bottom);
        screens.publish(&state, Seen::default(), start + PICTURE_PACE * at, false);
        let (header, is_same) = page.read(&state, at, &screens);
        assert!(!header.flags.is_keyframe && is_same, "{change:?}: its change comes covered too");
    }
}

#[test]
fn a_page_hears_a_transfer_start_and_end_with_nothing_redrawn() {
    let mut bench = Bench::new("screen-busy", Some(&answered()));
    let (glass, mut screens, state) = (Recorder::default(), judging(), bench.app.state.clone());
    watched(&state);
    let (top, bottom) = bench.screens();
    screens.show(&glass, top, bottom);
    let start = Instant::now();
    screens.publish(&state, Seen::default(), start, false);
    let mut page = Page::new();
    assert!(!page.read(&state, 0, &screens).0.flags.is_slowed);
    let upload = state.begin(Job::new(Kind::Upload, Subject::Path("/Videos/a.mp4".into())), 1, Reach::Anywhere);
    screens.publish(&state, Seen::default(), start + BUSY_PICTURE_PACE, false);
    assert!(page.read(&state, 1, &screens).0.flags.is_slowed, "the start reaches the page");
    upload.end(JobEnd::Done);
    screens.publish(&state, Seen::default(), start + BUSY_PICTURE_PACE * 2, false);
    let (header, is_same) = page.read(&state, 2, &screens);
    assert!(!header.flags.is_slowed && is_same, "so does the end");
}

/// Draws as the app does: judged while pages may watch.
fn draw(screens: &mut Screens, bench: &mut Bench, glass: &Recorder) {
    let (top, bottom) = bench.screens();
    screens.judge(&bench.app.state, bench.nav.judged(&top, &bottom));
    screens.show(glass, top, bottom);
}

#[test]
fn never_watched_home_makes_no_cover() {
    let mut bench = Bench::new("screen-cover-unwatched", Some(&answered()));
    let (glass, mut screens, state) = (Recorder::default(), Screens::default(), bench.app.state.clone());
    let (top, _) = bench.screens();
    assert!(matches!(&top.body, Top::Home(home) if home.pin.is_some()), "{:?}", top.body);
    draw(&mut screens, &mut bench, &glass);
    assert!(screens.cover.is_none() && screens.held_bytes() == 0, "nobody watches, yet a cover is made");
    screens.publish(&state, Seen::default(), Instant::now(), false);
    assert!(!state.is_watched() && !state.keeps_pictures());
    assert!(screens.cover.is_none() && screens.held_bytes() == 0, "nor kept");
}

#[test]
fn a_first_watcher_gets_home_covered_from_the_first_draw_after_it_came() {
    for is_dark in [false, true] {
        let mut bench = Bench::new("screen-first-cover", Some(&answered()));
        let (glass, mut screens, state) = (Recorder::default(), Screens::default(), bench.app.state.clone());
        let seen = if is_dark { DARK } else { Seen::default() };
        screens.set_unseen(is_dark);
        draw(&mut screens, &mut bench, &glass);
        // It comes between the frame's draw and its publish.
        watched(&state);
        let start = Instant::now();
        screens.publish(&state, seen, start, false);
        let ask = Ask { watcher: 1, since: 0, until: Instant::now() };
        assert!(matches!(state.watch(ask, &|| true), Watch::Nothing) && !screens.holds_pictures(), "{is_dark}");
        draw(&mut screens, &mut bench, &glass);
        screens.publish(&state, seen, start + PICTURE_PACE, false);
        let mut page = Page::new();
        let (header, is_same) = page.read(&state, 0, &screens);
        assert!(header.flags.is_keyframe && is_same && page.top != screens.top.pixels(), "{is_dark}: covered whole");
        assert!(screens.held_bytes() > screens.mirror.held_bytes(), "the cover is counted");
        state.seen([192, 168, 1, 20].into());
        draw(&mut screens, &mut bench, &glass);
        screens.publish(&state, seen, start + PICTURE_PACE * 2, false);
        let (header, is_same) = page.read(&state, header.number, &screens);
        assert!(!header.flags.is_keyframe && is_same, "{is_dark}: its change comes covered too");
        // It leaves, the cover goes; back, it waits for one.
        state.leave(1);
        screens.publish(&state, seen, start + PICTURE_PACE * 3, false);
        assert_eq!(screens.held_bytes(), 0, "{is_dark}");
        watched(&state);
        screens.publish(&state, seen, start + PICTURE_PACE * 4, false);
        assert!(matches!(state.watch(ask, &|| true), Watch::Nothing) && !screens.holds_pictures(), "{is_dark}");
        draw(&mut screens, &mut bench, &glass);
        screens.publish(&state, seen, start + PICTURE_PACE * 5, false);
        let (header, is_same) = Page::new().read(&state, 0, &screens);
        assert!(header.flags.is_keyframe && is_same, "{is_dark}: covered again");
    }
}

#[test]
fn the_app_and_server_together_hold_at_most_their_stated_bytes() {
    let mut bench = Bench::new("screen-noise-both", Some(&answered()));
    let (glass, mut screens, state) = (Recorder::default(), judging(), bench.app.state.clone());
    watched(&state);
    screens.set_unseen(true);
    let (top, bottom) = bench.screens();
    screens.show(&glass, top, bottom);
    // Two noises apart in every pixel: worst keyframe, worst change.
    let noise =
        |count: usize, seed: u16| -> Vec<u16> { (0..count).map(|at| (at as u16 ^ seed).wrapping_mul(40503)).collect() };
    let start = Instant::now();
    for (frame, seed) in (0..).zip([0, 0x5555]) {
        screens.top.blit(0, 0, mirror::TOP.w as i32, &noise(mirror::TOP.pixels(), seed));
        screens.bottom.blit(0, 0, mirror::BOTTOM.w as i32, &noise(mirror::BOTTOM.pixels(), seed));
        screens.mirror.drawn(Side::Top, true);
        screens.mirror.drawn(Side::Bottom, true);
        screens.publish(&state, DARK, start + PICTURE_PACE * frame, false);
    }
    let answers = [1, 2].map(|watcher| match state.watch(Ask { watcher, since: 0, until: Instant::now() }, &|| true) {
        Watch::Answer(answer) => answer,
        Watch::Nothing | Watch::Full => panic!("no answer for {watcher}"),
    });
    let (app, store) = (screens.held_bytes(), state.picture_bytes());
    // Should the store move on, answers keep borrowings and buffers.
    let borrowed = answers[0].size() + answers[1].size() + 2 * mirror::GATHERED_BYTES;
    eprintln!("app {app} B, store {store} B, answers {borrowed} B, most {} B", app + store + borrowed);
    assert_eq!((app, store, borrowed, app + store + borrowed), (872_144, 698_776, 1_413_138, 2_984_058));
}
