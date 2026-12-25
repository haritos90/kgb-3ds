//! The player beside the loop: lid, headphones, the HOME Menu.

use std::time::Instant;

use super::Loop;
use crate::music::lid_keys;
use crate::plat;
use crate::remote::Console;

impl Loop {
    /// Shoulder keys under a closed lid reach the player alone.
    pub(super) fn take_lid_keys(&mut self, console: &mut Console, now: Instant) {
        let context = lid_keys::Context {
            is_under_lid: self.lights.is_under_lid(),
            is_dark: self.lights.is_dark(),
            is_on: self.app.state.settings().music_lid_keys && self.app.music.view().is_live(),
        };
        let (plat, platform) = (&self.plat, &self.app.plat);
        let command = self.lid_keys.take_with_lid(console, context, now, |is_fresh| {
            is_fresh.then(|| platform.refresh_lid_now()).flatten().unwrap_or_else(|| plat.is_lid_open())
        });
        if let Some(command) = command {
            self.app.music.send(&self.app, command);
        }
    }

    /// Tells the player the lid, headphones and HOME Menu.
    pub(super) fn follow_music(&mut self) {
        if plat::take_sound_held() {
            self.app.music.suspended();
        }
        if self.app.music.has_link() {
            let is_shut = !self.plat.is_lid_open();
            self.app.music.follow(&self.app, is_shut, plat::has_headphones());
        }
    }
}
