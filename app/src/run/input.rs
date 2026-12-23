//! One frame's input: buttons, touch and pages' presses.

use std::time::Instant;

use ui::model::{Held, Touch};
use ui::screens::{Finger, Point, Press};

use super::Loop;
use crate::buttons::Buttons;
use crate::nav::{Filtered, LoneKeys};
use crate::plat;
use crate::remote::{Console, Joined, Read, Source};

/// Keys that act as a pair.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Combo {
    /// The screenshot keys came to be held together.
    Screenshot(Source),
    /// L and R together, as the lights admit them.
    Search,
}

/// One frame's buttons and touch, the console's and pages'.
pub(super) struct Pressed {
    pub(super) down: Buttons,
    pub(super) repeat: Buttons,
    pub(super) pad_edge: Buttons,
    pub(super) touch: Option<Touch>,
    /// Who pressed, and what lights the screens.
    pub(super) joined: Joined,
    /// The pair of keys that came down together.
    pub(super) combo: Option<Combo>,
    /// Keys held now, and the Circle Pad's height.
    pub(super) held: Buttons,
    pub(super) stick: i16,
}

impl Pressed {
    pub(super) fn is_empty(&self) -> bool {
        self.down.is_empty() && self.repeat.is_empty() && self.touch.is_none() && self.combo != Some(Combo::Search)
    }
}

impl Loop {
    /// Reads the buttons and what the touch acts on.
    pub(super) fn read_input(&mut self, now: Instant) -> Pressed {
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
    pub(super) fn held(&self, held: Buttons) -> Option<Held> {
        // Presses that act at once, or a test, light nothing.
        let is_lighting = self.is_lit() && !self.nav.takes_presses() && !self.nav.is_testing();
        let spot = || self.press.spot(self.screens.shown_bottom()).map(Held::Spot);
        self.lone.held(held).map(Held::Key).or_else(|| self.press.held()).or_else(spot).filter(|_| is_lighting)
    }
}
