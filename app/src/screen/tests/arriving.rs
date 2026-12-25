//! Pages that come one after another while nothing is pressed.

use std::time::Instant;

use server::period::{PICTURE_WAIT, WATCHER_SILENCE};
use ui::pace::Frames;

use super::{DARK, Page, draw};
use crate::mirror::{Drawing, Seen, drawing};
use crate::period::{DARK_STEP, FRAME};
use crate::screen::Screens;
use crate::tests::glass::Recorder;
use crate::tests::{Bench, answered};

/// Home as the loop draws and publishes it.
struct Passes {
    bench: Bench,
    screens: Screens,
    glass: Recorder,
    frames: Frames,
    now: Instant,
    is_lit: bool,
    /// Pages that came so far, each from its own device.
    came: u8,
}

impl Passes {
    fn new(name: &str) -> Passes {
        let now = Instant::now();
        let mut passes = Passes {
            bench: Bench::new(name, Some(&answered())),
            screens: Screens::default(),
            glass: Recorder::default(),
            frames: Frames::new(FRAME, now),
            now,
            is_lit: true,
            came: 0,
        };
        passes.pass();
        passes
    }

    fn pass(&mut self) {
        self.now += DARK_STEP;
        let state = self.bench.app.state.clone();
        state.hold_clock(Some(self.now));
        state.show_screens(self.is_lit);
        let may_draw = match drawing(false, self.is_lit, state.is_watched()) {
            Drawing::Shown => true,
            Drawing::Unseen => state.picture_due(self.now).is_some(),
            Drawing::Nothing => false,
        };
        let pace = self.bench.nav.pace(&self.bench.app, &self.bench.view);
        if may_draw && self.frames.is_due(pace, !self.screens.holds_pictures(), self.now) {
            self.screens.set_unseen(!self.is_lit);
            draw(&mut self.screens, &mut self.bench, &self.glass);
        }
        let seen = if self.is_lit { Seen::default() } else { DARK };
        self.screens.publish(&state, seen, self.now, false);
    }

    /// The screens go dark through one faded picture.
    fn fade(&mut self) {
        self.screens.dim(&self.glass, 128);
        self.is_lit = false;
        self.pass();
    }

    /// Whether a new page gets both screens in time.
    fn come(&mut self) -> bool {
        self.came += 1;
        let state = self.bench.app.state.clone();
        // Its device joins the top's list; the bottom stays.
        state.seen([192, 168, 1, self.came].into());
        let mut page = Page { watcher: self.came.into(), ..Page::new() };
        let passes = PICTURE_WAIT.as_millis() / DARK_STEP.as_millis();
        let got = (0..passes).find_map(|_| {
            let got = page.ask(&state, 0, &self.screens);
            if got.is_none() {
                self.pass();
            }
            got
        });
        got.is_some_and(|(header, is_same)| header.flags.is_keyframe && is_same)
    }

    /// The newest page leaves, or is silent until forgotten.
    fn go(&mut self, is_told: bool) {
        if is_told {
            self.bench.app.state.leave(self.came.into());
        } else {
            self.now += WATCHER_SILENCE;
        }
        self.pass();
        assert!(!self.bench.app.state.keeps_pictures());
    }
}

#[test]
fn every_page_that_comes_gets_both_screens_though_only_the_top_changed() {
    let mut missed = Vec::new();
    for is_told in [true, false] {
        let mut passes = Passes::new("screen-arriving");
        for is_lit in [true, false] {
            if !is_lit {
                passes.fade();
            }
            for page in 1..=3 {
                if !passes.come() {
                    missed.push((is_told, is_lit, page));
                }
                passes.go(is_told);
            }
        }
    }
    assert_eq!(missed, [], "without a picture: (says that it leaves, screens lit, page)");
}
