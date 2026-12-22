mod jump;
mod launch;
mod pocket;
mod serving;

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use server::config::{ScreensOff, Settings};
use server::platform::Power;
use server::state::{Active, Job, Kind, Note, Reach, State, Subject};
use ui::Canvas;
use ui::model::Key;
use ui::screens::{self, BOTTOM, TOP};

use super::{Fade, Input, Lights, Presence, Shell, Wait, Work, opens_lid};
use crate::buttons::Buttons;
use crate::nav::Flow;
use crate::period::{
    DARK_FADE_FRAMES, DARK_STEP, EXIT_FADE_FRAMES, LIGHT_AGAIN, LIGHT_BY_PRESS_EVERY, RESTART_SETTLE,
    UPDATE_RESTART_PAUSE,
};
use crate::tests::{Bench as AppBench, answered};

/// What the applet lets the user do.
struct Allowed {
    home: bool,
    sleep: bool,
}

/// A call the lights made on the console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Call {
    Backlight(bool),
    Dim(u32),
}

/// The console as the lights see it; tests move time.
struct Console {
    now: Instant,
    lid_open: bool,
    /// Optional stale cached state distinct from live `lid_open`.
    cached_lid_open: Option<bool>,
    lit: bool,
    /// Every backlight and dimming call, in order.
    calls: Vec<Call>,
    fails: bool,
    allowed: Allowed,
    relit: usize,
    lid_refreshed: usize,
    lid_sync_refreshed: usize,
    dropped: Vec<Power>,
    /// How often the log said it sleeps without a server.
    slept_unserved: usize,
    /// Presses of HOME or POWER; a jump answers one.
    presses: usize,
    jumps: usize,
    /// How often the screens said that the button waits.
    told_waits: usize,
    /// What the editor holds unsaved.
    unsaved: &'static str,
}

impl Console {
    fn new(now: Instant) -> Console {
        Console {
            now,
            lid_open: true,
            cached_lid_open: None,
            lit: true,
            calls: Vec::new(),
            fails: false,
            allowed: Allowed { home: true, sleep: true },
            relit: 0,
            lid_refreshed: 0,
            lid_sync_refreshed: 0,
            dropped: Vec::new(),
            slept_unserved: 0,
            presses: 0,
            jumps: 0,
            told_waits: 0,
            unsaved: "",
        }
    }

    /// Every backlight call, in order.
    fn asked(&self) -> Vec<bool> {
        self.calls.iter().filter_map(|call| if let Call::Backlight(on) = call { Some(*on) } else { None }).collect()
    }
}

impl Shell for Console {
    fn backlight(&mut self, on: bool) -> io::Result<()> {
        self.calls.push(Call::Backlight(on));
        if self.fails {
            return Err(io::ErrorKind::Other.into());
        }
        self.lit = on;
        Ok(())
    }

    fn is_lid_open(&mut self, _now: Instant) -> bool {
        self.cached_lid_open.unwrap_or(self.lid_open)
    }

    fn refresh_lid(&mut self) {
        self.lid_refreshed += 1;
    }

    fn refresh_lid_now(&mut self, _now: Instant) -> bool {
        self.lid_refreshed += 1;
        self.lid_sync_refreshed += 1;
        if self.cached_lid_open.is_some() {
            self.cached_lid_open = Some(self.lid_open);
        }
        self.lid_open
    }

    fn is_home_allowed(&self) -> bool {
        self.allowed.home
    }

    fn set_home_allowed(&mut self, on: bool) {
        self.allowed.home = on;
    }

    fn set_sleep_allowed(&mut self, on: bool) {
        self.allowed.sleep = on;
    }

    fn is_jump_asked(&self) -> bool {
        self.presses > self.jumps
    }

    fn jump(&mut self) {
        self.jumps += 1;
    }

    fn say_jump_waits(&mut self) {
        assert!(self.lit || !self.lid_open, "told on dark screens");
        self.told_waits += 1;
    }

    fn relit(&mut self) {
        self.relit += 1;
    }

    fn dim(&mut self, share: u32) {
        self.calls.push(Call::Dim(share));
    }

    fn now(&self) -> Instant {
        self.now
    }

    fn drop_power(&mut self, action: &Power) {
        self.dropped.push(action.clone());
    }

    fn sleeps_unserved(&mut self) {
        self.slept_unserved += 1;
    }

    fn holds_text(&self) -> bool {
        !self.unsaved.is_empty()
    }
}

/// The lights, the console and the state, frame by frame.
struct Bench {
    lights: Lights,
    console: Console,
    state: Arc<State>,
    work: Work,
    idle_after: Option<Duration>,
}

/// The least step that crosses a deadline.
const MOMENT: Duration = Duration::from_millis(1);
const NO_INPUT: Input = Input { wakes: false, opens: false, is_any: false };
/// A face key: the lid must be open.
const FACE_KEY: Input = Input { wakes: true, opens: true, is_any: true };
/// L under a closed lid.
const SHOULDER_KEY: Input = Input { wakes: true, opens: false, is_any: true };
const SERVING_UNDER_LID: Work = Work {
    is_writing: false,
    is_testing: false,
    server: Presence::Here,
    is_playing: false,
    is_listening: false,
    can_pocket_resume: false,
};

impl Bench {
    fn new(settings: &Settings) -> Bench {
        let now = Instant::now();
        Bench {
            lights: Lights::starting(now),
            console: Console::new(now),
            state: State::new(*settings),
            work: Work::default(),
            idle_after: settings.screens_off.after(),
        }
    }

    fn later(&mut self, by: Duration) {
        self.console.now += by;
    }

    /// One frame as the loop runs it; true leaves.
    fn frame(&mut self, input: Input, power: Option<Power>) -> bool {
        let (now, state) = (self.console.now, self.state.clone());
        if self.lights.begin_frame(&mut self.console, &state, (input, now), || power) {
            return true;
        }
        self.lights.wake_by_press(&mut self.console, &state, input.wakes);
        self.lights.dim_when_idle(&mut self.console, &state, now, (self.idle_after, false));
        self.lights.guard_work(&mut self.console, self.work, now);
        self.lights.fade(&mut self.console, &state);
        false
    }

    /// Asks for dark screens, as SELECT or the web page.
    fn darken(&mut self) {
        let (now, state) = (self.console.now, self.state.clone());
        self.lights.darken(&mut self.console, &state, now);
    }

    /// `count` frames without input.
    fn frames(&mut self, count: u32) {
        for _ in 0..count {
            self.frame(NO_INPUT, None);
        }
    }

    /// Frames without input until a fade ends.
    fn fade_out(&mut self) {
        while self.lights.is_fading() {
            self.frame(NO_INPUT, None);
        }
    }

    fn has_logged(&self, note: &Note) -> bool {
        self.state.with_log_since(0, |mut since| since.lines.any(|line| line.note == *note))
    }
}

/// A transfer that writes to the card while it lives.
fn writing(state: &Arc<State>) -> Active {
    state.begin(Job::new(Kind::Upload, Subject::Name("a.cia".into())), 1, Reach::Anywhere)
}

#[test]
fn a_restart_under_a_closed_lid_serves_until_lit_then_waits_two_seconds() {
    let mut bench = Bench::new(&Settings::default());
    bench.work = SERVING_UNDER_LID;
    bench.console.lid_open = false;
    assert!(!bench.frame(NO_INPUT, None));
    assert!(!bench.lights.is_lit() && !bench.console.lit, "the closed lid darkens the screens");
    assert!(!bench.console.allowed.sleep, "serving keeps the console awake");
    // The update installs and asks to restart.
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)));
    assert!(bench.has_logged(&Note::restart_waits_for_lid()));
    assert!(!bench.state.is_closing(), "the server keeps serving meanwhile");
    bench.later(UPDATE_RESTART_PAUSE * 4);
    assert!(!bench.frame(NO_INPUT, None), "a due restart waits for the lid");
    assert!(!bench.state.is_closing());
    // The lid opens: the screens come back first.
    bench.console.lid_open = true;
    assert!(!bench.frame(NO_INPUT, None));
    assert!(bench.lights.is_lit() && bench.console.lit && bench.console.relit == 1);
    assert!(!bench.state.is_closing(), "work is refused only once lit");
    bench.later(Duration::from_millis(100));
    assert!(!bench.frame(NO_INPUT, None));
    assert!(bench.state.is_closing() && bench.has_logged(&Note::closing_for_action()));
    bench.later(RESTART_SETTLE.saturating_sub(MOMENT));
    assert!(!bench.frame(NO_INPUT, None), "the screens stay lit a moment first");
    bench.later(MOMENT);
    assert!(bench.frame(NO_INPUT, None), "two seconds lit, the restart goes");
}

#[test]
fn a_restart_with_the_lid_open_closes_at_once_and_leaves_after_its_note() {
    let mut bench = Bench::new(&Settings::default());
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)));
    assert!(bench.state.is_closing() && !bench.has_logged(&Note::restart_waits_for_lid()));
    bench.later(UPDATE_RESTART_PAUSE);
    // Lit since the request: the note's pause covers the settling.
    assert!(bench.frame(NO_INPUT, None));
}

#[test]
fn a_restart_waits_for_writing_and_says_so_once() {
    let mut bench = Bench::new(&Settings::default());
    let upload = writing(&bench.state);
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)));
    bench.later(UPDATE_RESTART_PAUSE);
    assert!(!bench.frame(NO_INPUT, None) && !bench.frame(NO_INPUT, None));
    let told = bench
        .state
        .with_log_since(0, |since| since.lines.filter(|line| line.note == Note::restart_waits_for_work()).count());
    assert_eq!(told, 1);
    drop(upload);
    bench.state.with_transfers(|list| assert!(list.is_empty()));
    assert!(!bench.frame(NO_INPUT, None), "lit again from now");
    bench.later(RESTART_SETTLE);
    assert!(bench.frame(NO_INPUT, None));
}

#[test]
fn a_restart_waits_for_unsaved_text_and_refuses_no_work_meanwhile() {
    let mut bench = Bench::new(&Settings::default());
    bench.console.unsaved = "scale = 2";
    assert!(!bench.frame(NO_INPUT, Some(Power::Restart)));
    bench.later(UPDATE_RESTART_PAUSE * 4);
    assert!(!bench.frame(NO_INPUT, None), "restarted over unsaved text");
    assert!(!bench.state.is_closing(), "the text can still be saved");
    assert!(!bench.has_logged(&Note::restart_waits_for_lid()));
    bench.console.unsaved = "";
    assert!(!bench.frame(NO_INPUT, None) && bench.state.is_closing());
    bench.later(RESTART_SETTLE);
    assert!(bench.frame(NO_INPUT, None), "settled, the restart goes");
}

#[test]
fn a_face_key_proves_the_lid_open_and_a_shoulder_key_does_not() {
    assert!(opens_lid(Buttons::A, Buttons::empty()));
    assert!(opens_lid(Buttons::empty(), Buttons::DPAD_UP));
    assert!(!opens_lid(Buttons::L | Buttons::ZR, Buttons::R));
    let mut bench = Bench::new(&Settings::default());
    bench.work = SERVING_UNDER_LID;
    bench.console.lid_open = false;
    bench.frame(NO_INPUT, None);
    assert!(!bench.lights.is_lit());
    bench.frame(SHOULDER_KEY, None);
    assert!(!bench.lights.is_lit(), "L reaches past a closed lid");
    let refreshed = bench.console.lid_refreshed;
    // The reading still says closed; the key outweighs it.
    bench.frame(FACE_KEY, None);
    assert!(bench.lights.is_lit() && bench.console.lit);
    assert_eq!(bench.console.lid_refreshed, refreshed + 1, "the lid is read again");
}

#[test]
fn the_backlight_is_asked_again_after_lighting_and_on_a_press() {
    let mut bench = Bench::new(&Settings::default());
    bench.later(LIGHT_AGAIN.saturating_sub(MOMENT));
    bench.frame(NO_INPUT, None);
    assert!(bench.console.asked().is_empty());
    bench.later(MOMENT);
    bench.frame(NO_INPUT, None);
    assert_eq!(bench.console.asked(), [true], "once, a moment after lighting");
    bench.frame(NO_INPUT, None);
    assert_eq!(bench.console.asked(), [true]);
    bench.later(LIGHT_BY_PRESS_EVERY);
    bench.frame(FACE_KEY, None);
    bench.frame(FACE_KEY, None);
    assert_eq!(bench.console.asked(), [true, true], "a press asks, at most so often");
}

#[test]
fn a_failed_backlight_call_is_logged_and_dark_screens_stay_dark() {
    let mut bench = Bench::new(&Settings::default());
    bench.console.fails = true;
    let state = bench.state.clone();
    bench.lights.light(&mut bench.console, &state, false);
    let failed = io::Error::from(io::ErrorKind::Other);
    assert!(bench.lights.is_lit() && bench.has_logged(&Note::screens_off_failed(&failed)));
}

#[test]
fn idle_screens_go_dark_and_a_key_lights_them() {
    let settings = Settings { screens_off: ScreensOff::OneMinute, ..Settings::default() };
    let mut bench = Bench::new(&settings);
    let after = bench.idle_after.unwrap();
    bench.later(after.saturating_sub(MOMENT));
    bench.frame(NO_INPUT, None);
    assert!(bench.lights.is_lit());
    bench.later(MOMENT);
    bench.frame(NO_INPUT, None);
    bench.fade_out();
    assert!(bench.lights.is_dark() && !bench.console.lit);
    assert_eq!(bench.lights.wait(false), Wait::Sleep(DARK_STEP));
    let state = bench.state.clone();
    // The waking press does nothing else.
    assert!(bench.lights.wake_by_press(&mut bench.console, &state, true));
    assert!(bench.lights.is_lit() && bench.console.lit && bench.console.relit == 1);
    assert!(!bench.lights.wake_by_press(&mut bench.console, &state, true));
    bench.later(after.saturating_sub(MOMENT));
    bench.frame(NO_INPUT, None);
    assert!(bench.lights.is_lit(), "idle time counts from the lighting");
}

#[test]
fn input_holds_the_screens_on_and_the_off_setting_keeps_them_lit() {
    let settings = Settings { screens_off: ScreensOff::OneMinute, ..Settings::default() };
    let mut bench = Bench::new(&settings);
    let after = bench.idle_after.unwrap();
    for _ in 0..3 {
        bench.later(after / 2);
        bench.frame(FACE_KEY, None);
    }
    assert!(bench.lights.is_lit());
    let mut never = Bench::new(&Settings { screens_off: ScreensOff::Never, ..Settings::default() });
    assert!(never.idle_after.is_none());
    never.later(Duration::from_secs(3600));
    never.frame(NO_INPUT, None);
    assert!(never.lights.is_lit());
}

#[test]
fn writing_holds_home_and_sleep_and_lets_go_after() {
    let mut bench = Bench::new(&Settings::default());
    bench.work = Work { is_writing: true, ..bench.work };
    bench.frame(NO_INPUT, None);
    assert!(!bench.console.allowed.home && !bench.console.allowed.sleep);
    bench.work = Work { is_writing: false, ..bench.work };
    bench.frame(NO_INPUT, None);
    assert!(bench.console.allowed.home && bench.console.allowed.sleep);
}

#[test]
fn only_an_exit_from_lit_screens_fades() {
    let mut bench = Bench::new(&Settings::default());
    assert_eq!(bench.lights.exit_fade(true).map(|fade| fade.len()), Some(EXIT_FADE_FRAMES as usize));
    assert!(bench.lights.exit_fade(false).is_none(), "the system closed the app");
    let state = bench.state.clone();
    bench.lights.light(&mut bench.console, &state, false);
    assert!(bench.lights.exit_fade(true).is_none(), "dark by choice");
    let mut lidded = Bench::new(&Settings::default());
    lidded.work = SERVING_UNDER_LID;
    lidded.console.lid_open = false;
    lidded.frame(NO_INPUT, None);
    assert!(lidded.lights.exit_fade(true).is_none(), "dark under the lid");
    for action in [Power::Restart, Power::Reboot] {
        let mut leaving = Bench::new(&Settings::default());
        leaving.frame(NO_INPUT, Some(action.clone()));
        assert!(leaving.lights.exit_fade(true).is_none(), "{action:?} jumps instead");
    }
}

#[test]
fn an_exit_fades_both_screens_to_black_before_it_ends() {
    let mut app = AppBench::new("exit_fades", Some(&answered()));
    assert!(matches!(app.press(Key::Start), Flow::Exit));
    let (top, bottom) = app.screens();
    let (mut upper, mut lower) = (Canvas::new(TOP.0, TOP.1), Canvas::new(BOTTOM.0, BOTTOM.1));
    screens::draw_top(&mut upper, &top);
    screens::draw_bottom(&mut lower, &bottom);
    let is_black =
        |upper: &Canvas, lower: &Canvas| upper.pixels().iter().chain(lower.pixels()).all(|pixel| *pixel == 0);
    assert!(!is_black(&upper, &lower));
    let fade = Bench::new(&Settings::default()).lights.exit_fade(true).unwrap();
    let blacks: Vec<bool> = fade
        .map(|share| {
            upper.dim(share);
            lower.dim(share);
            is_black(&upper, &lower)
        })
        .collect();
    assert_eq!(blacks.len(), EXIT_FADE_FRAMES as usize);
    assert_eq!((blacks.first(), blacks.last()), (Some(&false), Some(&true)), "{blacks:?}");
}

#[test]
fn going_dark_eases_the_picture_to_black_before_the_backlight_goes_off() {
    let mut bench = Bench::new(&Settings::default());
    bench.darken();
    assert!(bench.lights.is_lit() && bench.lights.is_fading() && bench.console.calls.is_empty());
    bench.fade_out();
    let faded: Vec<Call> = Fade::new(DARK_FADE_FRAMES).map(Call::Dim).chain([Call::Backlight(false)]).collect();
    assert_eq!(bench.console.calls, faded);
    assert!(bench.lights.is_dark() && !bench.console.lit);
    // Waking stays instant.
    let state = bench.state.clone();
    assert!(bench.lights.wake_by_press(&mut bench.console, &state, true));
    assert_eq!(bench.console.calls.last(), Some(&Call::Backlight(true)));
}

#[test]
fn a_key_or_a_tap_during_the_fade_brings_the_picture_back() {
    // A tap reaches the lights as a key does.
    for press in [FACE_KEY, SHOULDER_KEY] {
        let mut bench = Bench::new(&Settings::default());
        bench.darken();
        bench.frames(5);
        bench.frame(press, None);
        assert!(bench.lights.is_lit() && !bench.lights.is_fading() && bench.console.relit == 1);
        bench.frames(DARK_FADE_FRAMES * 2);
        assert_eq!(bench.console.calls.len(), 5, "five dims, then nothing: {:?}", bench.console.calls);
        assert!(bench.console.lit && bench.console.asked().is_empty());
    }
}

#[test]
fn a_closed_lid_darkens_at_once() {
    let mut bench = Bench::new(&Settings::default());
    bench.console.lid_open = false;
    bench.darken();
    assert_eq!(bench.console.calls, [Call::Backlight(false)]);
    assert!(bench.lights.is_dark() && !bench.lights.is_fading());
    // Closed while fading: dark at once, and once opened.
    let mut serving = Bench::new(&Settings::default());
    serving.work = SERVING_UNDER_LID;
    serving.darken();
    serving.frame(NO_INPUT, None);
    serving.console.lid_open = false;
    serving.frame(NO_INPUT, None);
    assert!(!serving.lights.is_fading() && !serving.console.lit);
    assert_eq!(serving.console.calls, [Call::Dim(Fade::new(DARK_FADE_FRAMES).next().unwrap()), Call::Backlight(false)]);
    serving.console.lid_open = true;
    serving.frame(NO_INPUT, None);
    assert!(serving.lights.is_dark() && !serving.console.lit);
}
