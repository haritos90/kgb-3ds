//! What the lights call: backlight, lid, applet and screens.

use std::io;
use std::time::Instant;

use ctru::services::apt::Apt;
use ctru::services::gfx::Gfx;
use server::failure::Failure;
use server::music::player::{Hold, Status};
use server::platform::Power;
use server::state::Note;
use server::toast::Toast;
use ui::pace::Frames;

use super::{Loop, Pressed};
use crate::app::App;
use crate::lights::{Lights, Presence, Shell, Work};
use crate::nav::Nav;
use crate::plat::{self, Plat};
use crate::platform::Wants;
use crate::screen::Screens;
use crate::view::View;

/// The console and the loop's screens, for the lights.
pub(super) struct Console<'a> {
    apt: &'a mut Apt,
    screens: &'a mut Screens,
    frames: &'a mut Frames,
    nav: &'a mut Nav,
    view: &'a mut View,
    app: &'a App,
    plat: &'a Plat,
    graphics: &'a Gfx,
}

impl<'a> Console<'a> {
    fn app(&self) -> &'a App {
        self.app
    }
}

impl Shell for Console<'_> {
    fn order_light(&mut self, is_on: bool) {
        self.plat.order_light(is_on);
    }

    fn take_light_answer(&mut self) -> Option<io::Result<()>> {
        plat::take_light_answer()
    }

    fn is_lid_open(&mut self, _now: Instant) -> bool {
        self.plat.is_lid_open()
    }

    fn refresh_lid(&mut self) {
        self.plat.poll_lid();
    }

    fn guard_home(&mut self, is_busy: bool) {
        plat::HOME.settle(is_busy, |is_on| {
            if self.apt.is_home_allowed() != is_on {
                self.apt.set_home_allowed(is_on);
            }
        });
    }

    fn set_sleep_allowed(&mut self, is_on: bool) {
        self.apt.set_sleep_allowed(is_on);
    }

    fn is_jump_asked(&self) -> bool {
        plat::is_home_asked()
    }

    fn take_home_rejected(&mut self) -> bool {
        // The button test only shows the press.
        plat::take_home_rejected() && !self.nav.is_testing()
    }

    fn jump(&mut self) -> bool {
        plat::HOME.leave(|| self.apt.jump_to_home_menu())
    }

    fn say_jump_waits(&mut self) {
        self.app.refusals.toast(Toast::ButtonsWait, &[]);
        self.frames.forget();
    }

    fn relit(&mut self) {
        self.screens.forget();
        self.frames.forget();
        self.plat.poll_status(Wants { reads_power: true, stays_connected: self.app.server.is_some() });
        self.view.status.sample_shown(self.app, true);
        self.nav.relit(self.app);
    }

    fn dim(&mut self, share: u32) {
        self.screens.dim(self.graphics, share);
    }

    fn now(&self) -> Instant {
        Instant::now()
    }

    fn drop_power(&mut self, action: &Power) {
        self.app.noted_jumps.take_back_off_thread(self.app, action);
    }

    fn check_power(&self, action: &Power) -> Option<Result<(), Failure>> {
        self.app.plat.listing().check_power_now(action)
    }

    fn say_not_started(&mut self, why: Failure) {
        self.app.refusals.because(Toast::NotStarted, why);
        self.frames.forget();
    }

    fn sleeps_unserved(&mut self) {
        self.app.state.log(Note::sleep_under_lid(&self.app.note.text()));
    }

    fn holds_text(&self) -> bool {
        self.nav.holds_text()
    }
}

impl Loop {
    /// The lights, and what they call, borrowed apart.
    fn lights(&mut self) -> (&mut Lights, Console<'_>) {
        let console = Console {
            apt: &mut self.apt,
            screens: &mut self.screens,
            frames: &mut self.frames,
            nav: &mut self.nav,
            view: &mut self.view,
            app: &self.app,
            plat: &self.plat,
            graphics: &self.graphics,
        };
        (&mut self.lights, console)
    }

    /// Sleeps or goes HOME as the system asks; false closes.
    pub(super) fn heed_system(&mut self) -> bool {
        plat::sleep_when_asked();
        let (lights, mut console) = self.lights();
        let app = console.app();
        lights.heed_jump(&mut console, &app.state);
        !plat::is_close_ordered()
    }

    /// The keyboard has the screens; installs may begin meanwhile.
    pub(super) fn keep_home(&mut self) {
        let (_, mut console) = self.lights();
        console.guard_home(true);
    }

    pub(super) fn is_lit(&self) -> bool {
        self.lights.is_lit()
    }

    /// Turns the screens on or off.
    pub(super) fn light(&mut self, is_on: bool) {
        let (lights, mut console) = self.lights();
        lights.light(&mut console, is_on);
    }

    /// Eases the screens to black, then turns them off.
    pub(super) fn darken(&mut self, now: Instant) {
        let (lights, mut console) = self.lights();
        lights.darken(&mut console, now);
    }

    /// Darkens a fading frame; true while the fade lasts.
    pub(super) fn fade(&mut self) -> bool {
        let (lights, mut console) = self.lights();
        lights.fade(&mut console)
    }

    /// The backlight asked again, a power request noted; true leaves.
    pub(super) fn begin_frame(&mut self, pressed: &Pressed, now: Instant) -> bool {
        let input = pressed.joined.lights(!pressed.is_empty());
        let (lights, mut console) = self.lights();
        let (app, plat) = (console.app(), console.plat);
        lights.begin_frame(&mut console, &app.state, (input, now), || plat.take_power())
    }

    /// A press on dark or fading screens only lights them.
    pub(super) fn wake_by_press(&mut self, wakes: bool) -> bool {
        let (lights, mut console) = self.lights();
        lights.wake_by_press(&mut console, wakes)
    }

    /// Whether the lights admit a chord.
    pub(super) fn admits_chord(&mut self, now: Instant) -> bool {
        let (lights, mut console) = self.lights();
        lights.admits_chord(&mut console, now)
    }

    /// Back from sleep: lit, unless the lid keeps them dark.
    pub(super) fn woke(&mut self) {
        let (lights, mut console) = self.lights();
        lights.woke(&mut console);
    }

    /// Turns lit screens off as SELECT does, once idle enough.
    pub(super) fn dim_when_idle(&mut self, now: Instant) {
        let holds = self.nav.holds_screens(&self.app);
        let after = self.app.state.settings().screens_off.after();
        self.view.dark_in = self.lights.dark_in(now, (after, holds));
        let (lights, mut console) = self.lights();
        lights.dim_when_idle(&mut console, now, (after, holds));
    }

    /// What the app closes for; drops any waiting jump.
    pub(super) fn finish_leaving(&mut self) -> Option<Power> {
        let (lights, mut console) = self.lights();
        lights.finish_leaving(&mut console)
    }

    /// Keeps HOME, sleep and the lid from breaking running work.
    pub(super) fn guard_work(&mut self, now: Instant) {
        let (settings, view) = (self.app.state.settings(), self.app.music.view());
        let is_pocket_paused = view.status == Status::Paused(Hold::Asked);
        let work = Work {
            is_writing: self.app.state.is_writing(),
            is_asking: self.app.state.is_only_asking(),
            is_testing: self.nav.is_testing(),
            server: if settings.serves_with_lid_closed { self.app.presence() } else { Presence::Unwanted },
            is_playing: self.app.music.keeps_awake(now),
            is_listening: settings.music_lid_keys && view.is_live(),
            can_pocket_resume: is_pocket_paused && settings.music_lid_keys && plat::has_headphones(),
        };
        let (lights, mut console) = self.lights();
        lights.guard_work(&mut console, work, now);
    }
}
