//! What the buttons and the touch screen report.

use std::time::Instant;

use server::config::ScreenshotKeys;
use ui::model::controls::screenshot;
use ui::model::{Key, STICK_REST, Steer, Step, Tab, Touch};

use crate::buttons::Buttons;
use crate::period::PRESS_LIMIT;
use crate::remote::Source;

#[cfg(test)]
mod tests;

/// The shoulder keys act on nothing but a screenshot.
const SHOULDERS: Buttons = Buttons::ZL.union(Buttons::ZR);

/// The keys of `keys`, as the screens name them.
pub fn shot_keys(keys: ScreenshotKeys) -> [Key; 2] {
    match keys {
        ScreenshotKeys::XAndY => screenshot::X_Y,
        ScreenshotKeys::ZlAndZr => screenshot::ZL_ZR,
    }
}

/// The keys of `keys` as console bits.
fn shot_buttons(keys: ScreenshotKeys) -> Buttons {
    shot_keys(keys).into_iter().fold(Buttons::empty(), |all, key| all | Buttons::from(key))
}

/// One frame's input, read once for every handler.
pub struct Keys {
    /// Pressed now, a tapped button included.
    down: Buttons,
    touch: Option<Touch>,
    /// Rows to move down; held keys repeat.
    pub up_down: i32,
    /// Rows to move down on a tap or tilt.
    pub up_down_edge: i32,
    /// Steps to the right.
    pub side: i32,
    /// Steps to the right, including hold repeats.
    pub side_repeat: i32,
    /// Tabs to the right, by L and R.
    pub turn: i32,
    /// The visible row that was tapped.
    pub row: Option<usize>,
    /// The row of keys a finger has stayed on.
    pub hold_row: Option<usize>,
    /// The visible row whose switch was tapped.
    pub switch: Option<usize>,
    /// The filter chip that was tapped.
    pub chip: Option<usize>,
    /// The tab that was tapped.
    pub tab: Option<Tab>,
    /// The arrow tapped beside a field or a value.
    pub step: Option<Step>,
    /// The offset a drag or glide scrolls to, in pixels.
    pub scroll: Option<i32>,
    /// The search control was tapped.
    pub is_search: bool,
    /// How far a drag moves a picture's window.
    pub pan: Option<(i32, i32)>,
    /// Where a finger left the seek bar, in thousandths.
    pub seek: Option<u32>,
    /// Software volume touched on the player bar, 0 to 100.
    pub volume: Option<u8>,
    /// L and R came down together.
    pub is_chord: bool,
    /// Who pressed: the console or a watching page.
    pub source: Source,
    /// D-pad Up or Down held: 1 down, -1 up.
    pub hold: i32,
    /// A D-pad Up or Down that let go before repeating.
    pub tap: i32,
    /// The Circle Pad's height, up positive.
    pub stick: i16,
}

/// Result of filtering one frame through `LoneKeys`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filtered {
    /// L and R came down together.
    pub is_chord: bool,
    /// D-pad directions firing their initial step.
    pub pad_edge: Buttons,
}

impl Keys {
    /// From pressed, repeating, D-pad edge, held and touch inputs.
    pub fn new(
        mut down: Buttons,
        mut repeat: Buttons,
        mut pad_edge: Buttons,
        (held, stick): (Buttons, i16),
        touch: Option<Touch>,
    ) -> Keys {
        let (mut row, mut hold_row, mut switch, mut chip, mut tab) = (None, None, None, None, None);
        let (mut step, mut scroll, mut is_search, mut pan) = (None, None, false, None);
        let (mut seek, mut volume) = (None, None);
        match touch {
            Some(Touch::Key(key)) => {
                let bit = Buttons::from(key);
                down |= bit;
                repeat |= bit;
                pad_edge |= bit;
            }
            Some(Touch::Row(i)) => row = Some(i),
            Some(Touch::Hold(i)) => hold_row = Some(i),
            Some(Touch::Switch(i)) => switch = Some(i),
            Some(Touch::Filter(i)) => chip = Some(i),
            Some(Touch::Tab(touched)) => tab = Some(touched),
            Some(Touch::Step(arrow)) => step = Some(arrow),
            Some(Touch::Scroll(first)) => scroll = Some(first),
            Some(Touch::Search) => is_search = true,
            Some(Touch::Pan { x, y }) => pan = Some((x, y)),
            Some(Touch::Seek(at)) => seek = Some(at),
            Some(Touch::Volume(level)) => volume = Some(level),
            Some(Touch::Playing | Touch::WhenDone) | None => {}
        }
        let pad =
            |keys: Buttons| i32::from(keys.contains(Buttons::DPAD_DOWN)) - i32::from(keys.contains(Buttons::DPAD_UP));
        let hold = pad(held);
        let up_edge = pad_edge.contains(Buttons::DPAD_UP) || down.contains(Buttons::CPAD_UP);
        let down_edge = pad_edge.contains(Buttons::DPAD_DOWN) || down.contains(Buttons::CPAD_DOWN);
        let side_bits = down | repeat;
        Keys {
            down,
            touch,
            up_down: i32::from(repeat.intersects(Buttons::DOWN)) - i32::from(repeat.intersects(Buttons::UP)),
            up_down_edge: i32::from(down_edge) - i32::from(up_edge),
            side: i32::from(down.intersects(Buttons::RIGHT)) - i32::from(down.intersects(Buttons::LEFT)),
            side_repeat: i32::from(side_bits.intersects(Buttons::RIGHT))
                - i32::from(side_bits.intersects(Buttons::LEFT)),
            turn: i32::from(down.contains(Buttons::R)) - i32::from(down.contains(Buttons::L)),
            row,
            hold_row,
            switch,
            chip,
            tab,
            step,
            scroll,
            is_search,
            pan,
            seek,
            volume,
            is_chord: false,
            source: Source::Console,
            hold,
            tap: if hold == 0 { pad(repeat) } else { 0 },
            stick,
        }
    }

    /// These keys, with `is_chord` set.
    pub fn with_chord(self, is_chord: bool) -> Keys {
        Keys { is_chord, ..self }
    }

    /// The same input, made by `source`.
    pub fn by(self, source: Source) -> Keys {
        Keys { source, ..self }
    }

    /// What a smooth column follows this frame.
    pub fn steer(&self) -> Steer {
        Steer { scroll: self.scroll, hold: self.hold, tap: self.tap, side: self.side, stick: self.stick }
    }

    pub fn is_pressed(&self, key: Key) -> bool {
        self.down.contains(Buttons::from(key))
    }

    /// Whether this input holds anything beyond `key` or rest.
    pub fn has_other(&self, key: Key) -> bool {
        !self.only(&[key])
            || self.tab.is_some()
            || self.scroll.is_some()
            || self.is_chord
            || self.up_down != 0
            || self.side_repeat != 0
            || self.hold != 0
            || i64::from(self.stick).abs() > STICK_REST
    }

    /// Whether only `keys`, a tab or a scroll came in.
    pub fn only(&self, keys: &[Key]) -> bool {
        let allowed = keys.iter().fold(Buttons::empty(), |all, key| all | Buttons::from(*key));
        let is_tapped = self.row.or(self.hold_row).or(self.switch).or(self.chip).is_some()
            || self.step.is_some()
            || self.seek.is_some()
            || self.volume.is_some();
        (self.down - allowed).is_empty()
            && !is_tapped
            && !self.is_search
            && !self.is_playing()
            && !self.is_when_done()
            && self.pan.is_none()
    }

    /// The mini-player strip was tapped.
    pub fn is_playing(&self) -> bool {
        self.touch == Some(Touch::Playing)
    }

    /// The control of what follows the last job was tapped.
    pub fn is_when_done(&self) -> bool {
        self.touch == Some(Touch::WhenDone)
    }

    /// A tap came in, on a button or not.
    pub fn is_touched(&self) -> bool {
        self.touch.is_some()
    }
}

/// Non-pad buttons held alongside the D-pad.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Company {
    None,
    /// A lone acting button just went down.
    Rollover,
    /// Any other button, or an already-held acting button.
    Spoil,
}

/// Buttons act on a lone, short release; the D-pad repeats.
pub struct LoneKeys {
    /// Buttons down with no other button so far.
    alone: Buttons,
    /// What the console itself held in the last pass.
    own: Buttons,
    /// When the lone press began.
    since: Option<Instant>,
    /// D-pad keys held, not yet repeating.
    pad_alone: Buttons,
    /// D-pad keys that had company during this hold.
    pad_spoiled: Buttons,
    /// D-pad keys whose release or repeat acts.
    pad_live: Buttons,
}

impl Default for LoneKeys {
    fn default() -> LoneKeys {
        let none = Buttons::empty();
        LoneKeys { alone: none, own: none, since: None, pad_alone: none, pad_spoiled: none, pad_live: none }
    }
}

impl LoneKeys {
    const WATCHED: [Key; 8] = [Key::A, Key::B, Key::X, Key::Y, Key::L, Key::R, Key::Start, Key::Select];
    /// Buttons that act on the item under the cursor.
    const ACTING: [Key; 4] = [Key::A, Key::X, Key::Y, Key::Select];
    /// The D-pad alone: the Circle Pad lights nothing.
    const PAD: [Key; 4] = [Key::Up, Key::Down, Key::Left, Key::Right];

    /// Watched keys act on release; returns chord and D-pad edges.
    pub fn filter(
        &mut self,
        down: &mut Buttons,
        repeat: &mut Buttons,
        (held, own): (Buttons, Buttons),
        up: Buttons,
        now: Instant,
    ) -> Filtered {
        let buttons = Self::WATCHED.into_iter().fold(Buttons::TOUCH | SHOULDERS, |all, key| all | Buttons::from(key));
        // Only what the same side holds is a key's company.
        let consoles = std::mem::replace(&mut self.own, own) | own;
        let beside = |key: Buttons| if consoles.intersects(key) { own } else { held - own };
        let pressed = *down;
        let company = |key: Buttons| Self::company(pressed, beside(key), buttons);
        let pad_edge = self.pad(down, repeat, held, company, up);
        // Held too long: the release acts on nothing.
        if self.since.take_if(|since| now.duration_since(*since) >= PRESS_LIMIT).is_some() {
            self.alone = Buttons::empty();
        }
        let is_chord = self.is_chord(*down, beside(*down - (*down - Buttons::L_AND_R)), buttons);
        for key in Self::WATCHED.map(Buttons::from) {
            let has_company = beside(key).intersects(buttons - key);
            if down.contains(key) {
                self.alone.set(key, !has_company);
                if !has_company {
                    self.since = Some(now);
                }
            } else if has_company {
                self.alone.remove(key);
            }
            down.remove(key);
            if up.contains(key) && self.alone.contains(key) {
                self.alone.remove(key);
                down.insert(key);
            }
        }
        Filtered { is_chord, pad_edge }
    }

    /// How held non-pad buttons treat a pending D-pad tap.
    fn company(down: Buttons, held: Buttons, buttons: Buttons) -> Company {
        if !held.intersects(buttons) {
            return Company::None;
        }
        let is_rollover = Self::ACTING
            .into_iter()
            .map(Buttons::from)
            .any(|key| down.contains(key) && held.contains(key) && !(held | down).intersects(buttons - key));
        if is_rollover { Company::Rollover } else { Company::Spoil }
    }

    /// L and R held, nothing else, one of them new.
    fn is_chord(&self, down: Buttons, held: Buttons, buttons: Buttons) -> bool {
        // The older shoulder must still be a lone press.
        let first = Buttons::L_AND_R - down;
        held.has_chord(down, Buttons::L_AND_R)
            && !held.intersects(buttons - Buttons::L_AND_R)
            && self.alone.contains(first)
    }

    /// A short press acts on release; a hold repeats.
    fn pad(
        &mut self,
        down: &mut Buttons,
        repeat: &mut Buttons,
        held: Buttons,
        company: impl Fn(Buttons) -> Company,
        up: Buttons,
    ) -> Buttons {
        let mut pad_edge = Buttons::empty();
        let is_active = |key: &Buttons| {
            held.contains(*key) || down.contains(*key) || (self.pad_alone.contains(*key) && up.contains(*key))
        };
        let active = Self::PAD.map(Buttons::from).into_iter().filter(is_active).count();
        for key in Self::PAD.map(Buttons::from) {
            let has_company = company(key) != Company::None;
            let is_rollover = company(key) == Company::Rollover && active == 1;
            let (is_press, is_repeat) = (down.contains(key), repeat.contains(key) && !down.contains(key));
            down.remove(key);
            repeat.remove(key);
            let is_pending = self.pad_alone.contains(key) && !self.pad_spoiled.contains(key);
            let flushes = is_rollover && (is_press || is_pending);
            if is_press {
                self.pad_alone.insert(key);
                self.pad_spoiled.set(key, has_company);
            } else if has_company {
                self.pad_spoiled.insert(key);
            }
            let is_live = !self.pad_spoiled.contains(key);
            // A repeat ends the release's own step.
            let acts = flushes || (is_live && if up.contains(key) { self.pad_alone.contains(key) } else { is_repeat });
            if acts {
                down.insert(key);
                repeat.insert(key);
                if flushes || self.pad_alone.contains(key) {
                    pad_edge.insert(key);
                }
            }
            if flushes || is_repeat || up.contains(key) {
                self.pad_alone.remove(key);
            }
            let is_acting = is_press || is_repeat || self.pad_live.contains(key);
            self.pad_live.set(key, is_live && is_acting && !up.contains(key));
        }
        pad_edge
    }

    /// The held key whose release or D-pad repeat acts.
    pub fn held(&self, held: Buttons) -> Option<Key> {
        let (watched, pad) = (Self::WATCHED.map(|key| (key, self.alone)), Self::PAD.map(|key| (key, self.pad_live)));
        watched.into_iter().chain(pad).find_map(|(key, acting)| {
            let bit = Buttons::from(key);
            (acting.contains(bit) && held.contains(bit)).then_some(key)
        })
    }

    /// Removes ZL and ZR; whose shot, as `keys` become held.
    pub fn take_shot(
        keys: ScreenshotKeys,
        down: &mut Buttons,
        repeat: &mut Buttons,
        (held, own): (Buttons, Buttons),
    ) -> Option<Source> {
        let keys = shot_buttons(keys);
        // X and Y stay: each held spoils the other's release.
        let is_shot = held.contains(keys) && down.intersects(keys);
        down.remove(SHOULDERS);
        repeat.remove(SHOULDERS);
        // A page's key makes the shot a page's.
        is_shot.then(|| if own.contains(keys) { Source::Console } else { Source::Page })
    }

    /// Drops presses that only woke the screens.
    pub fn forget(&mut self) {
        self.alone = Buttons::empty();
        self.own = Buttons::empty();
        self.since = None;
        self.pad_alone = Buttons::empty();
        self.pad_spoiled = Buttons::empty();
        self.pad_live = Buttons::empty();
    }
}
