//! Strips and rows drawn alone still reach the glass whole.

use std::cell::RefCell;
use std::time::Instant;

use server::platform::Media;
use ui::Canvas;
use ui::model::{Bottom, BottomScreen, Key, Tab, TopScreen, Touch};
use ui::screens::{self, TITLE_LIST_ROWS};
use ui::slide::Run;

use super::whole;
use crate::buttons::Buttons;
use crate::nav::Keys;
use crate::nav::tests::finish_search;
use crate::period::{SLIDE, SLIDE_STEP};
use crate::screen::{Glass, Screens, Side};
use crate::tests::glass::{Recorder, Shown};
use crate::tests::{Bench, answered};

/// Games on the card, enough to scroll.
const GAMES: u64 = 24;
const FIRST_GAME: u64 = 0x0004_0000_0010_0000;

/// Two alternating framebuffers per screen, like the console.
struct DoubleGlass {
    recorder: Recorder,
    top: RefCell<([Vec<u16>; 2], usize)>,
    bottom: RefCell<([Vec<u16>; 2], usize)>,
}

impl DoubleGlass {
    fn new() -> DoubleGlass {
        let top = vec![0; (screens::TOP.0 * screens::TOP.1) as usize];
        let bottom = vec![0; (screens::BOTTOM.0 * screens::BOTTOM.1) as usize];
        DoubleGlass {
            recorder: Recorder::default(),
            top: RefCell::new(([top.clone(), top], 0)),
            bottom: RefCell::new(([bottom.clone(), bottom], 0)),
        }
    }

    fn take(&self) -> Vec<Shown> {
        self.recorder.take()
    }

    /// The front buffer of `side`.
    fn front(&self, side: Side) -> Vec<u16> {
        let slot = match side {
            Side::Top => &self.top,
            Side::Bottom => &self.bottom,
        };
        let (buffers, back) = &*slot.borrow();
        buffers[1 - *back].clone()
    }
}

impl Glass for DoubleGlass {
    fn show<'a>(&self, side: Side, runs: impl Iterator<Item = Run<'a>>) {
        let runs: Vec<Run<'a>> = runs.collect();
        self.recorder.show(side, runs.iter().copied());
        let slot = match side {
            Side::Top => &self.top,
            Side::Bottom => &self.bottom,
        };
        let (buffers, back) = &mut *slot.borrow_mut();
        let target = &mut buffers[*back];
        for run in runs {
            let count = run.pixels.len().min(target.len().saturating_sub(run.at));
            target[run.at..run.at + count].copy_from_slice(&run.pixels[..count]);
        }
        *back = 1 - *back;
    }
}

/// A blank canvas drawing as `like` does.
fn blank(like: &Canvas) -> Canvas {
    let mut canvas = Canvas::new(like.w, like.h);
    canvas.set_palette(like.palette);
    canvas.set_locale(like.locale());
    canvas
}

/// What full draws of `top` and `bottom` show.
fn drawn_whole(screens: &Screens, top: &TopScreen, bottom: &BottomScreen) -> ([Shown; 2], Vec<u16>, Vec<u16>) {
    let (mut full_top, mut full_bottom) = (blank(&screens.top), blank(&screens.bottom));
    screens::draw_top(&mut full_top, top);
    screens::draw_bottom(&mut full_bottom, bottom);
    (
        [whole(Side::Top, &full_top), whole(Side::Bottom, &full_bottom)],
        full_top.pixels().to_vec(),
        full_bottom.pixels().to_vec(),
    )
}

#[test]
fn a_slide_then_scrolled_rows_reach_the_glass_as_full_draws() {
    let mut bench = Bench::new("screen-strips", Some(&answered()));
    bench.list_titles((0..GAMES).map(|n| FIRST_GAME + n), Media::Sd);
    bench.tap(Touch::Tab(Tab::Titles));
    let (glass, mut screens) = (DoubleGlass::new(), Screens::default());
    let start = Instant::now();
    // Slide to Homebrew, then back onto the populated list.
    let (top, bottom) = bench.screens_at(start);
    screens.show(&glass, top, bottom);
    bench.press(Key::Left);
    let (top, bottom) = bench.screens_at(start);
    screens.show(&glass, top, bottom);
    let settled = start + SLIDE;
    let (top, bottom) = bench.screens_at(settled);
    screens.show(&glass, top, bottom);
    glass.take();
    bench.press(Key::Right);
    // The slide's steps and end, then rows scrolled under it.
    let steps = (0..).map(|step| settled + SLIDE_STEP * step).take_while(|at| *at < settled + SLIDE);
    let slide: Vec<(Instant, Option<Key>)> = steps.chain([settled + SLIDE]).map(|at| (at, None)).collect();
    let scrolls = (1..=TITLE_LIST_ROWS + 2).map(|i| (settled + SLIDE * 2 + SLIDE_STEP * i as u32, Some(Key::Down)));
    let mut drawn = 0;
    let mut scrolled = 0;
    for (at, key) in slide.into_iter().chain(scrolls) {
        if let Some(key) = key {
            bench.press(key);
        }
        let (top, bottom) = bench.screens_at(at);
        screens.show(&glass, top.clone(), bottom.clone());
        let shown = glass.take();
        let (both, full_top, full_bottom) = drawn_whole(&screens, &top, &bottom);
        let is_shown = |call: &Shown| shown.iter().any(|each| each.side == call.side);
        let wanted: Vec<Shown> = both.into_iter().filter(is_shown).collect();
        let elapsed = at.saturating_duration_since(settled);
        assert_eq!(shown, wanted, "the build {elapsed:?} in");
        assert_eq!(glass.front(Side::Top), full_top, "top front buffer {elapsed:?} in");
        assert_eq!(glass.front(Side::Bottom), full_bottom, "bottom front buffer {elapsed:?} in");
        if key.is_some() {
            assert_eq!(shown.len(), 2, "scrolling drew both screens");
            scrolled += 1;
        }
        drawn += shown.len();
    }
    assert!(drawn > scrolled * 2, "the slide drew both screens");
    assert_eq!(scrolled, TITLE_LIST_ROWS + 2, "rows scrolled across the list");
}

#[test]
fn clearing_search_mid_slide_updates_the_bottom_header_on_the_glass() {
    let mut bench = Bench::new("screen-clear-search", Some(&answered()));
    bench.tap(Touch::Tab(Tab::Titles));
    let (glass, mut screens) = (DoubleGlass::new(), Screens::default());
    let start = Instant::now();
    let empty = Buttons::empty();
    bench.keys(&Keys::new(empty, empty, empty, (empty, 0), None).with_chord(true));
    finish_search(&mut bench, "zzz");
    let (top, bottom) = bench.screens_at(start);
    screens.show(&glass, top, bottom);
    // Switch to Homebrew so chips slide while searched.
    bench.press(Key::Left);
    let (top, first) = bench.screens_at(start);
    let Bottom::TitlePanel(before) = first.body.clone() else { panic!("not a title panel") };
    assert!(before.is_searched);
    screens.show(&glass, top, first);
    // Clear search mid-slide with the card unchanged.
    bench.press(Key::B);
    let (top, second) = bench.screens_at(start + SLIDE_STEP);
    let Bottom::TitlePanel(after) = &second.body else { panic!("not a title panel") };
    assert!(!after.is_searched && before.shift != after.shift);
    screens.show(&glass, top.clone(), second.clone());
    let (_, _, full_bottom) = drawn_whole(&screens, &top, &second);
    assert!(glass.front(Side::Bottom) == full_bottom, "bottom header differs after clearing search");
}
