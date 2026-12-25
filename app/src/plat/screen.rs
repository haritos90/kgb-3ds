//! The memory the two screens show.

use std::ffi::c_void;

use ctru::applets::swkbd::{Button, ButtonConfig, Filters, Kind, SoftwareKeyboard, ValidInput};
use ctru::linear::LinearAllocator;
use ctru::services::apt::Apt;
use ctru::services::gfx::{Gfx, Screen, Swap};
use ctru_sys::GSPGPU_FlushDataCache;
use ui::slide::Run;

use super::power::note_typing;
use crate::screen::{Glass, Side};

/// Pixels primed: more than both frame buffers.
const PRIMED_PIXELS: usize = 0x10_0000;

/// Fills what the screens show before the first frame.
pub fn prime(color: u16) {
    let mut pixels = Vec::new_in(LinearAllocator);
    if pixels.try_reserve_exact(PRIMED_PIXELS).is_ok() {
        pixels.resize(PRIMED_PIXELS, color);
    }
}

impl Glass for Gfx {
    #[optimize(speed)]
    fn show<'a>(&self, side: Side, runs: impl Iterator<Item = Run<'a>>) {
        match side {
            Side::Top => present_runs(&mut *self.top_screen.borrow_mut(), runs),
            Side::Bottom => present_runs(&mut *self.bottom_screen.borrow_mut(), runs),
        }
    }
}

/// Shows runs of pixels, each copied to its place.
fn present_runs<'a, S: Screen + Swap>(screen: &mut S, runs: impl Iterator<Item = Run<'a>>) {
    let frame = screen.raw_framebuffer();
    let room = frame.width * frame.height;
    // Copies at most the screen's buffer.
    let fitted = runs.map(|run| (run.at, run.pixels.len().min(room.saturating_sub(run.at)), run.pixels));
    for (at, count, pixels) in fitted.filter(|(_, count, _)| *count > 0) {
        let to = frame.ptr.wrapping_add(at * size_of::<u16>());
        // SAFETY: `to` has room for `count` pixels; `pixels` holds them.
        unsafe { libc::memcpy(to.cast(), pixels.as_ptr().cast(), count * size_of::<u16>()) };
    }
    let bytes = room * size_of::<u16>();
    // SAFETY: `frame` holds `bytes`.
    let _ = unsafe { GSPGPU_FlushDataCache(frame.ptr.cast::<c_void>(), bytes as u32) };
    screen.swap_buffers();
}

/// Asks for at most `limit` UTF-16 units; none when cancelled.
pub fn ask_text(apt: &Apt, graphics: &Gfx, hint: &str, primed: String, limit: u16) -> Option<String> {
    let mut keyboard = SoftwareKeyboard::new(Kind::Normal, ButtonConfig::LeftRight);
    keyboard.set_hint_text(Some(hint));
    keyboard.set_initial_text(Some(primed.into()));
    keyboard.set_max_text_len(limit);
    // The limit alone asks for exactly that length.
    keyboard.set_validation(ValidInput::Anything, Filters::empty());
    let typed = keyboard.launch(apt, graphics);
    note_typing();
    match typed {
        Ok((text, Button::Right)) => Some(text),
        _ => None,
    }
}
