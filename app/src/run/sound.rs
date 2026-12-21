//! The player beside the loop: lid, headphones, the HOME Menu.

use std::time::Instant;

use super::Loop;
use crate::music::lid_keys;
use crate::plat;
use crate::remote::Console;

impl Loop {
    /// Cached lid state, scheduling a background read when due.
    fn is_lid_open(&mut self, now: Instant) -> bool {
        if self.lid.is_due(now) {
            self.plat.poll_lid();
        }
        self.plat.is_lid_open()
    }

    /// Shoulder keys under a closed lid reach the player alone.
    pub(super) fn take_lid_keys(&mut self, console: &mut Console, now: Instant) {
        let context = lid_keys::Context {
            is_under_lid: self.lights.is_under_lid(),
            is_dark: self.lights.is_dark(),
            is_on: self.app.state.settings().music_lid_keys && self.app.music.view().is_live(),
        };
        let (lid, plat, platform) = (&mut self.lid, &self.plat, &self.app.plat);
        let command = self.lid_keys.take_with_lid(console, context, now, |is_fresh| {
            if is_fresh {
                if let Some(open) = platform.refresh_lid_now() {
                    lid.note_checked(now);
                    return open;
                }
            } else if lid.is_due(now) {
                plat.poll_lid();
            }
            plat.is_lid_open()
        });
        if let Some(command) = command {
            self.app.music.send(&self.app, command);
        }
    }

    /// Tells the player the lid, headphones and HOME Menu.
    pub(super) fn follow_music(&mut self, now: Instant) {
        if plat::take_sound_held() {
            self.app.music.suspended();
        }
        if self.app.music.has_link() {
            let is_shut = !self.is_lid_open(now);
            self.app.music.follow(&self.app, is_shut, plat::has_headphones());
        }
    }
}
