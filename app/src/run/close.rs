//! Closing: the server stops, transfers let go, then a jump.

use std::time::Instant;

use server::platform::Power;
use server::state::UpdateNote;
use ui::fade::Fade;
use ui::pace::Pace;

use super::Loop;
use crate::mirror::Seen;
use crate::period::{CLOSE_STEP, CLOSE_WAIT, JUMP_WAIT};
use crate::plat;
use crate::update;

impl Loop {
    /// Draws while transfers let go and the server stops.
    fn wait_for_close(&mut self, is_shown: bool) {
        let deadline = Instant::now() + CLOSE_WAIT;
        loop {
            let now = Instant::now();
            let is_settling = self.app.is_settling() || self.proof.is_settling() || self.plat.is_dismissing(now);
            if !is_settling || now >= deadline {
                break;
            }
            if !is_shown {
                std::thread::sleep(CLOSE_STEP);
                continue;
            }
            if self.frames.is_due(Pace::Moving, false, now) {
                self.view.status.follow(&self.app);
                self.draw();
            }
            self.graphics.wait_for_vblank();
        }
    }

    /// Darkens both screens to black; the system may cut it.
    fn fade_out(&mut self, fade: Fade) {
        for share in fade {
            if !self.apt.main_loop() {
                return;
            }
            self.screens.dim(&self.graphics, share);
            self.graphics.wait_for_vblank();
        }
    }

    /// Closes the server, then acts on a requested jump.
    pub(super) fn finish(mut self: Box<Self>, is_shown: bool) {
        let closing = Seen { is_closing: true, ..self.seen() };
        self.screens.publish(&self.app.state, closing, Instant::now(), true);
        // Asked before dark screens come back: those do not fade.
        let fade = self.lights.exit_fade(is_shown);
        // Screens and speed come back for whatever runs next.
        if !self.is_lit() {
            self.light(true);
        }
        self.plat.order_speed(true);
        self.beacon.stop(&self.app);
        self.nav.apply(&mut self.app);
        self.proof.finish(&self.app);
        plat::HOME.close();
        plat::close_sound();
        self.app.shut_down();
        self.plat.dismiss();
        self.wait_for_close(is_shown);
        plat::release();
        self.app.flush_settings();
        self.app.keep_done();
        self.nav.keep_music_cache(&self.app);
        self.nav.keep_marks(&self.app);
        self.apt.set_home_allowed(true);
        self.apt.set_sleep_allowed(true);
        if let Some(fade) = fade {
            self.fade_out(fade);
        }
        let Some(action) = self.finish_leaving() else { return };
        if action == Power::Restart {
            let installed = self.app.state.finished_installs().pop();
            update::leave_note(self.app.sd.as_ref(), &UpdateNote::leaving(self.nav.tab_name(), installed.as_ref()));
        }
        let jumped = plat::perform(&self.apt, &action).is_ok();
        if !jumped {
            self.app.noted_jumps.take_back(self.app.sd.as_ref(), &self.app.state, &action);
        }
        if jumped && (!action.is_jump() || plat::relaunches()) {
            let until = Instant::now() + JUMP_WAIT;
            while self.apt.main_loop() && Instant::now() < until {
                self.graphics.wait_for_vblank();
            }
        }
    }
}
