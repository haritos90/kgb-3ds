//! The main loop: each frame as a row of phases.

mod close;
mod light;
mod poll;
mod sound;

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use ctru::prelude::*;
use ctru::services::gfx::Swap;
use ctru::services::gspgpu::FramebufferFormat;
use server::config::Settings;
use server::mirror::ConsoleOnly;
use server::net::backoff::Backoff;
use server::state::{Note as LogNote, UpdateNote};
use server::time::Formats;
use server::wifi::Link;
use ui::Label;
use ui::model::{Held, Key, Touch};
use ui::pace::{Frames, Pace};
use ui::screens::{Debounce, Finger, Point, Press};
use ui::slide::Slide;

use crate::app::App;
use crate::buttons::Buttons;
use crate::done;
use crate::language;
use crate::lights::{Lights, Wait};
use crate::mirror::{self, Drawing, Seen};
use crate::music::lid_keys::LidKeys;
use crate::nav::{self, Beacon, Filtered, Flow, Frame, Keys, LoneKeys, Nav};
use crate::note::Note;
use crate::old_tickets;
use crate::period::{FRAME, KEY_REPEAT_DELAY, KEY_REPEAT_INTERVAL, TAB_SLIDE_FRAMES};
use crate::plat::fs::Sd;
use crate::plat::{self, Lid, Plat};
use crate::remote::{Console, Inputs, Joined, Read, Source};
use crate::screen::{self, Screens};
use crate::takeover;
use crate::trial::Proof;
use crate::undo;
use crate::update;
use crate::view::View;

/// `outcome`'s value; only the panic screen can report this early.
#[expect(clippy::panic, reason = "only the panic screen can report early service failure")]
fn opened<T, E: fmt::Debug>(outcome: Result<T, E>, service: Label) -> T {
    outcome.unwrap_or_else(|error| panic!("{}: {error:?}", language::text(service)))
}

/// Keys that act as a pair.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Combo {
    /// The screenshot keys came to be held together.
    Screenshot(Source),
    /// L and R together, as the lights admit them.
    Search,
}

/// One frame's buttons and touch, the console's and pages'.
struct Pressed {
    down: Buttons,
    repeat: Buttons,
    pad_edge: Buttons,
    touch: Option<Touch>,
    /// Who pressed, and what lights the screens.
    joined: Joined,
    /// The pair of keys that came down together.
    combo: Option<Combo>,
    /// Keys held now, and the Circle Pad's height.
    held: Buttons,
    stick: i16,
}

impl Pressed {
    fn is_empty(&self) -> bool {
        self.down.is_empty() && self.repeat.is_empty() && self.touch.is_none() && self.combo != Some(Combo::Search)
    }
}

/// What acting on a frame's input led to.
enum Acted {
    Nothing,
    Redraw,
    Exit,
}

/// What the loop keeps; the app drops before its services.
pub struct Loop {
    nav: Box<Nav>,
    view: View,
    proof: Proof,
    app: App,
    /// The console, as the loop alone calls it.
    plat: Arc<Plat>,
    lone: LoneKeys,
    /// Presses from watching pages.
    inputs: Inputs,
    /// Keeps a lost touch down until the touch delay ends.
    debounce: Debounce,
    press: Press,
    /// What the screens last lit.
    lit: Option<Held>,
    lid: Lid,
    /// Shoulder keys under a closed lid, for the player.
    lid_keys: LidKeys,
    /// Lock-free view of whether audio plays or primes.
    audio_active: Arc<AtomicBool>,
    /// The backlight, the lid, and a requested leave.
    lights: Lights,
    /// Builds the screens on a change, not on a timer.
    frames: Frames,
    next_poll: Instant,
    /// When to ask for Wi-Fi again.
    reconnect: Backoff,
    /// Wi-Fi as the last check saw it, for the log.
    link: Option<Link>,
    /// Last applied background status sample stamp.
    status_stamp: u32,
    /// Lights the LED when the last job ends.
    beacon: Beacon,
    /// Dropped before the services it gives back.
    _console: plat::Held,
    _sockets: plat::SocketService,
    apt: Apt,
    hid: Hid,
    screens: Box<Screens>,
    graphics: Gfx,
}

#[inline(never)]
fn new_screens() -> Box<Screens> {
    Box::default()
}

/// The screens, as an update's `note` left them.
#[inline(never)]
#[optimize(size)]
fn new_nav(app: &App, note: Option<&UpdateNote>) -> Box<Nav> {
    let mut nav = Box::new(Nav::starting(app));
    if let Some(note) = note {
        nav.restore(note);
        let from = update::replaced(note);
        app.state.log(LogNote::app_updated(&from, server::VERSION));
        app.state.resume_update(note);
        nav.updated(&from, &app.state.settings());
    }
    nav
}

impl Loop {
    /// Opens the console's services and shows the first frame.
    #[optimize(size)]
    pub fn start() -> Box<Loop> {
        // Opened early for the theme; a failure waits for graphics.
        let early = Sd::open().ok();
        // Before anything reads the app's folder.
        let left = early.as_ref().map(|sd| takeover::take_over(sd));
        // Only the theme and language are read this early.
        let stored = early.as_ref().map_or_default(|sd| Settings::load(sd, Formats::default()).settings);
        let theme = stored.theme;
        language::set(&stored);
        plat::screen::prime(screen::background(theme));
        let graphics = opened(
            Gfx::with_formats_shared(FramebufferFormat::Rgb565, FramebufferFormat::Rgb565),
            Label::ServiceGraphics,
        );
        graphics.top_screen.borrow_mut().set_double_buffering(true);
        graphics.bottom_screen.borrow_mut().set_double_buffering(true);
        // The last run may have ended dark.
        let is_lit = plat::backlight(true).is_ok();
        let sd = Arc::new(early.unwrap_or_else(|| opened(Sd::open(), Label::ServiceSdCard)));
        let left = left.unwrap_or_else(|| takeover::take_over(sd.as_ref()));
        let resume = update::take_note(sd.as_ref());
        // The first frame goes up before the slow start.
        let mut screens = new_screens();
        screens.set_theme(theme);
        screens.boot(&graphics, resume.is_some());
        let hid = opened(Hid::new(), Label::ServiceInput);
        let apt = opened(Apt::new(), Label::ServiceApplet);
        plat::full_speed(true);
        let sockets = opened(plat::SocketService::open(stored.socket_service_bytes as usize), Label::ServiceNetwork);
        let plat = Arc::new(Plat::new());
        plat::hook_apt();
        plat::repeat_keys(KEY_REPEAT_DELAY, KEY_REPEAT_INTERVAL);
        let app = App::new(plat.clone(), sd);
        done::restore(&app);
        server::install::link::read_unfinished(app.storages.as_ref(), &app.state);
        app.state.scan_card_too();
        plat.load_titles(&app.state, &app.storages);
        old_tickets::clear(&app);
        undo::sweep_at_start(&app);
        left.into_iter().for_each(|left| app.state.log(LogNote::move_item_failed(&left.path, left.cause)));
        let proof = Proof::begin(&app);
        let nav = new_nav(&app, resume.as_ref());
        let now = Instant::now();
        let audio_active = app.music.audio_active_flag();
        let mut started = Box::new(Loop {
            nav,
            view: View::new(app.plat.as_ref()),
            proof,
            app,
            plat,
            lone: LoneKeys::default(),
            inputs: Inputs::default(),
            debounce: Debounce::default(),
            press: Press::default(),
            lit: None,
            lid: Lid::new(),
            lid_keys: LidKeys::default(),
            audio_active,
            lights: Lights::starting(now),
            frames: Frames::new(FRAME, now),
            next_poll: now,
            reconnect: poll::reconnect(),
            link: None,
            status_stamp: 0,
            beacon: Beacon::default(),
            _console: plat::Held,
            _sockets: sockets,
            apt,
            hid,
            screens,
            graphics,
        });
        if !is_lit {
            started.light(true);
        }
        started.view.status.use_battery_sampler();
        started.plat.poll_status(false, true, false);
        started
    }

    /// Runs frames until the app is left, then closes it.
    pub fn run(mut self: Box<Self>) {
        // Left by the app itself, the screens are its own.
        let is_shown = loop {
            if !self.heed_system() {
                break false;
            }
            match self.frame() {
                Some(Wait::Frame) => self.graphics.wait_for_vblank(),
                Some(Wait::Sleep(pause)) => std::thread::sleep(pause),
                None => break true,
            }
        };
        self.finish(is_shown);
    }

    /// One pass: how to wait, or none to end.
    fn frame(&mut self) -> Option<Wait> {
        let now = Instant::now();
        self.resume(now);
        self.follow_music(now);
        let pressed = self.read_input(now);
        if self.begin_frame(&pressed, now) {
            return None;
        }
        let redraw = match self.act(&pressed, now) {
            Acted::Exit => return None,
            Acted::Redraw => true,
            Acted::Nothing => false,
        };
        if self.nav.is_leaving(&self.app) {
            return None;
        }
        // The countdown before a power action can be cancelled.
        if (self.lights.is_dark() || self.lights.is_fading()) && self.nav.is_counting() {
            self.light(true);
        }
        self.dim_when_idle(now);
        match self.app.state.take_screens_asked() {
            Some(true) => self.light(true),
            Some(false) => self.darken(now),
            None => {}
        }
        self.app.state.show_console_only(self.nav.console_only());
        let polled = now >= self.next_poll;
        if polled {
            self.poll(now);
        } else if self.app.has_server_news() {
            self.follow(self.is_wifi_seen(), now);
        }
        self.guard_work(now);
        self.app.state.show_lid_closed(self.lights.is_under_lid());
        self.follow_beacon(pressed.joined.console.wakes, now);
        // A finished job shows the frame it ends.
        let finished = nav::take_finished();
        self.apply_status(now);
        self.view.status.take_space(&self.app.state);
        let seeking = self.nav.set_seek_preview(self.press.seeking());
        let lit = self.held(pressed.held);
        let is_relit = std::mem::replace(&mut self.lit, lit) != lit;
        // A fading frame darkens the picture instead.
        let is_asked = redraw || finished || is_relit || seeking;
        let is_fading = self.fade();
        self.app.state.show_screens(self.is_lit());
        match mirror::drawing(is_fading, self.is_lit(), self.app.state.is_watched()) {
            Drawing::Shown => {
                self.draw_when_due(now, is_asked || !self.screens.holds_pictures());
                // A press acts as usual, then ends any slide.
                self.screens.step(&self.graphics, pressed.joined.console.wakes);
            }
            Drawing::Unseen if self.app.state.picture_due(now).is_some() => {
                self.draw_when_due(now, is_asked || !self.screens.holds_pictures());
            }
            Drawing::Unseen | Drawing::Nothing => {}
        }
        self.screens.save_shot(&self.app);
        self.screens.publish(&self.app.state, self.seen(), now, false);
        // Dark and idle: fewer wakeups, and a New 3DS slows.
        let is_full = self.is_lit() || self.app.state.transfer_count() > 0 || self.app.plat.io().is_full_speed;
        let needs_speed = is_full || self.audio_active.load(Ordering::Acquire);
        if self.plat.is_new_3ds {
            plat::full_speed(needs_speed);
        }
        self.nav.follow_motion(&self.app, self.is_lit());
        self.nav.follow_camera(&self.app, self.is_lit());
        Some(self.lights.wait(is_full))
    }

    /// What the page's next picture says besides its pixels.
    fn seen(&self) -> Seen {
        Seen { is_dark: !self.is_lit(), console_only: self.nav.console_only(), ..Seen::default() }
    }

    /// Makes the next frame draw both screens whole.
    fn redraw_all(&mut self) {
        self.screens.forget();
        self.frames.forget();
    }

    /// Wi-Fi as the last poll saw it.
    fn is_wifi_seen(&self) -> bool {
        self.link.as_ref().is_some_and(|link| link.is_up)
    }

    /// Reads the buttons and what the touch acts on.
    fn read_input(&mut self, now: Instant) -> Pressed {
        self.hid.scan_input();
        self.nav.drop_presses(&mut self.lone, &mut self.press);
        let (down, up) = (plat::buttons(self.hid.keys_down()), plat::buttons(self.hid.keys_up()));
        let keys = Read { down, up, repeat: plat::keys_repeating(), held: plat::buttons(self.hid.keys_held()) };
        let settings = self.app.state.settings();
        let at = keys.held.contains(Buttons::TOUCH).then(|| self.hid.touch_position());
        let at = at.map(|(x, y)| Point { x: i32::from(x), y: i32::from(y) });
        let finger = self.debounce.filter(at, now, settings.touch_delay.after());
        let mut console = Console { keys, finger, stick: self.hid.circlepad_position().1 };
        self.take_lid_keys(&mut console, now);
        let mut joined = self.inputs.join(console, &self.app.state, now, self.nav.takes_presses());
        let Read { mut down, up, mut repeat, held } = joined.keys;
        let shot_keys = settings.screenshot_keys.on(self.plat.is_new_3ds);
        let shot = LoneKeys::take_shot(shot_keys, &mut down, &mut repeat, (held, joined.own));
        if !(down - Buttons::TOUCH).is_empty() {
            self.press.stop();
        }
        let Filtered { is_chord, pad_edge } = if self.nav.takes_presses() {
            // The PIN pad and key sequences type on the press.
            self.lone.forget();
            Filtered { is_chord: false, pad_edge: down }
        } else {
            self.lone.filter(&mut down, &mut repeat, (held, joined.own), up, now)
        };
        // Shoulders reach past a closed lid; read it again.
        let is_chord = is_chord && self.admits_chord(now);
        let combo = shot.map(Combo::Screenshot).or(is_chord.then_some(Combo::Search));
        if joined.is_finger_taken {
            self.press = Press::default();
        }
        // Console touches on dark or fading screens only light them.
        if (self.lights.is_dark() || self.lights.is_fading()) && finger != Finger::Up {
            self.press.forget();
        }
        let touch = joined.touch(&mut self.press, self.screens.shown_bottom(), now);
        down.remove(Buttons::TOUCH);
        Pressed { down, repeat, pad_edge, touch, joined, combo, held, stick: joined.stick }
    }

    /// A lone key, else what a still finger touches.
    fn held(&self, held: Buttons) -> Option<Held> {
        // Presses that act at once, or a test, light nothing.
        let is_lighting = self.is_lit() && !self.nav.takes_presses() && !self.nav.is_testing();
        let spot = || self.press.spot(self.screens.shown_bottom()).map(Held::Spot);
        self.lone.held(held).map(Held::Key).or_else(|| self.press.held()).or_else(spot).filter(|_| is_lighting)
    }

    /// Picks up after the HOME menu and after sleep.
    fn resume(&mut self, now: Instant) {
        if let Some((away, behind)) = plat::take_resumed() {
            self.app.returned(away, behind);
            self.beacon.returned(&self.app);
            self.redraw_all();
            self.press.forget();
            self.lights.resumed(now);
        }
        if plat::take_woke() {
            // The lid read before sleep is stale.
            self.lid.refresh();
            self.plat.poll_lid();
            self.woke();
            if self.app.server.is_some() {
                self.app.restart(Note::WokeFromSleep, now);
            }
        }
    }

    /// Hands input to the button test, the backlight or tabs.
    fn act(&mut self, pressed: &Pressed, now: Instant) -> Acted {
        let is_page = pressed.joined.source == Source::Page;
        // The button test reads every control itself.
        if self.nav.is_testing() && (self.is_lit() || is_page) {
            // A page's tap on the test's own B leaves it.
            let touch = pressed.touch.filter(|touch| !is_page || *touch == Touch::Key(Key::B));
            self.nav.test(&self.app, &self.plat.sample(&self.hid), touch);
            return Acted::Redraw;
        }
        if self.wake_by_press(pressed.joined.console.wakes) {
            self.lone.forget();
            return Acted::Nothing;
        }
        if let Some(Combo::Screenshot(by)) = pressed.combo.filter(|_| self.is_lit()) {
            self.screens.shoot(by);
        }
        // Page presses act on dark screens, which stay dark.
        let is_acting = self.is_lit() || is_page || self.inputs.holds();
        // A smooth scroll follows held keys every frame.
        if !is_acting || (pressed.is_empty() && !self.nav.steers(&self.app)) {
            return Acted::Nothing;
        }
        let is_chord = pressed.combo == Some(Combo::Search);
        // Repeats and scrolls leave the server alone.
        let is_new = !pressed.down.is_empty()
            || is_chord
            || pressed
                .touch
                .is_some_and(|touch| !matches!(touch, Touch::Scroll(_) | Touch::Pan { .. } | Touch::Volume(_)));
        let keys =
            Keys::new(pressed.down, pressed.repeat, pressed.pad_edge, (pressed.held, pressed.stick), pressed.touch)
                .with_chord(is_chord);
        let keys = keys.by(pressed.joined.source);
        let flow = self.nav.handle(&mut self.app, &self.view, &keys);
        self.slide_tabs();
        match flow {
            Flow::Exit => return Acted::Exit,
            Flow::Dark => self.darken(now),
            Flow::Type(input) => {
                let typing = Seen { console_only: ConsoleOnly::Typing, ..self.seen() };
                self.app.state.show_console_only(ConsoleOnly::Typing);
                self.screens.publish(&self.app.state, typing, now, true);
                let text = plat::screen::ask_text(&self.apt, &self.graphics, input.hint, &input.initial);
                self.nav.typed(&self.app, text);
                self.screens.forget();
            }
            Flow::Screenshot => self.screens.shoot(pressed.joined.source),
            Flow::Note(label) => self.screens.note(label),
            Flow::Stay => {}
            Flow::Still => return Acted::Nothing,
        }
        // The screens show what the press changed.
        if is_new {
            self.follow(self.is_wifi_seen(), now);
        }
        Acted::Redraw
    }

    /// Slides the screens after a tab change, unless turned off.
    fn slide_tabs(&mut self) {
        if let Some(turn) = self.nav.take_turn() {
            let is_on = self.app.state.settings().has_tab_animation;
            self.screens.slide(Slide::after(turn, TAB_SLIDE_FRAMES, is_on));
        }
    }

    /// Builds the screens when what they show changed.
    fn draw_when_due(&mut self, now: Instant, is_asked: bool) {
        let pace = if self.screens.is_moving() { Pace::Moving } else { self.nav.pace(&self.app, &self.view) };
        if self.frames.is_due(pace, is_asked, now) {
            self.draw();
        }
        // Work that found no thread tries again after a pause.
        nav::retry_refused(&mut self.frames);
    }

    fn draw(&mut self) {
        self.app.state.with_transfers(|list| self.view.rates.update(list));
        self.view.log.pull(&self.app.state);
        let frame = Frame::new(&self.app, &self.view);
        self.screens.set_theme(self.nav.theme(&frame.settings));
        language::set(self.nav.drawn(&frame.settings));
        let (top, bottom) = nav::light(self.lit, self.nav.screens(&frame));
        if let Some(raised) = self.app.refusals.take_toast() {
            self.screens.raise(&raised);
        }
        self.screens.set_unseen(!self.is_lit());
        self.screens.judge(&self.app.state, self.nav.judged(&top, &bottom));
        self.screens.show(&self.graphics, top, bottom);
    }
}
