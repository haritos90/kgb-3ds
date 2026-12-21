//! The use rate the app times and the page shows.

use super::State;
use crate::battery::{Reading, Use};
use crate::lock::LockExt;

impl State {
    /// Takes the level and charger the status row read.
    pub fn note_battery(&self, level: u8, is_charging: bool) {
        let at = self.uptime();
        self.battery.locked().note(Reading { at, level, is_charging });
    }

    /// Takes the nominal capacity of this console's battery, in mAh.
    pub fn set_battery_capacity(&self, capacity_mah: u32) {
        self.battery.locked().set_capacity(capacity_mah);
    }

    /// The use rate now.
    pub fn use_rate(&self) -> Use {
        self.battery.locked().rate(self.uptime())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;

    #[test]
    fn readings_make_a_rate_the_page_can_read() {
        let state = State::new(Settings::default());
        assert_eq!(state.use_rate(), Use::Unread);
        state.note_battery(80, false);
        assert_eq!(state.use_rate(), Use::Measuring);
        state.note_battery(80, true);
        assert_eq!(state.use_rate(), Use::Charging);
    }
}
