//! The outer camera, in memory: a test shows each picture.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

use server::failure::Failure;
use server::lock::LockExt;
use ui::Canvas;
use ui::model::{Bottom, BottomScreen, QrCode, Tab};
use ui::screens::{BOTTOM, draw_bottom};

use super::Pause;
use crate::platform::{Camera, Ended, PIXELS, Picture, WIDTH};

/// What the camera shows, and who holds it open.
#[derive(Default)]
pub struct Lens {
    state: Mutex<Shot>,
    /// Camera opens wait here first.
    pub open_pause: Pause,
    /// Opens panic while set.
    pub is_broken: AtomicBool,
    active_opens: AtomicUsize,
    max_concurrent_opens: AtomicUsize,
}

#[derive(Default)]
struct Shot {
    newest: Option<Picture>,
    ended: Option<Ended>,
    is_open: bool,
    opens: u32,
    open_threads: Vec<ThreadId>,
    /// Opening fails so, while set.
    refusal: Option<Failure>,
}

/// A text's code as the app draws it, camera-sized.
pub fn code_picture(text: &str) -> Arc<[u16]> {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    let body = Bottom::Qr(QrCode { link: text.into() });
    draw_bottom(&mut canvas, &BottomScreen { tab: Tab::Home, body, prompt: None, flow: None, held: None });
    let margin = (WIDTH as i32 - BOTTOM.0) / 2;
    let pixel = |at: usize| {
        let (x, y) = ((at % WIDTH) as i32 - margin, (at / WIDTH) as i32);
        canvas.pixel(x.clamp(0, BOTTOM.0 - 1), y)
    };
    (0..PIXELS).map(pixel).collect()
}

impl Lens {
    /// The next picture, whole; none shows before an open.
    pub fn show(&self, pixels: Arc<[u16]>) {
        let mut shot = self.state.locked();
        let seq = shot.newest.as_ref().map_or(0, |picture| picture.seq) + 1;
        shot.newest = Some(Picture { seq, pixels });
    }

    /// The camera stops by itself, as on HOME or failure.
    pub fn end(&self, ended: Ended) {
        self.state.locked().ended = Some(ended);
    }

    /// Opens fail as `failure` would.
    pub fn refuse(&self, failure: Failure) {
        self.state.locked().refusal = Some(failure);
    }

    pub fn is_open(&self) -> bool {
        self.state.locked().is_open
    }

    pub fn opens(&self) -> u32 {
        self.state.locked().opens
    }

    pub fn open_threads(&self) -> Vec<ThreadId> {
        self.state.locked().open_threads.clone()
    }

    pub fn max_concurrent_opens(&self) -> usize {
        self.max_concurrent_opens.load(Ordering::Acquire)
    }

    pub fn is_opening(&self) -> bool {
        self.active_opens.load(Ordering::Acquire) > 0
    }

    /// A fresh start, or the refusal set.
    pub fn open(self: &Arc<Self>) -> io::Result<Box<dyn Camera>> {
        assert!(!self.is_broken.load(Ordering::Relaxed), "a broken camera");
        let now = self.active_opens.fetch_add(1, Ordering::AcqRel) + 1;
        self.max_concurrent_opens.fetch_max(now, Ordering::AcqRel);
        self.open_pause.pass();
        let mut shot = self.state.locked();
        self.active_opens.fetch_sub(1, Ordering::AcqRel);
        shot.open_threads.push(std::thread::current().id());
        if let Some(failure) = shot.refusal {
            return Err(failure.io(io::ErrorKind::Other));
        }
        let open_threads = std::mem::take(&mut shot.open_threads);
        *shot = Shot { is_open: true, opens: shot.opens + 1, open_threads, ..Shot::default() };
        Ok(Box::new(Opened(self.clone())))
    }
}

/// The camera as a screen holds it; closed when dropped.
struct Opened(Arc<Lens>);

impl Camera for Opened {
    fn newest(&self) -> Option<Picture> {
        self.0.state.locked().newest.clone()
    }

    fn ended(&self) -> Option<Ended> {
        self.0.state.locked().ended.clone()
    }
}

impl Drop for Opened {
    /// Lets its pictures go, as the console's camera does.
    fn drop(&mut self) {
        let mut shot = self.0.state.locked();
        (shot.is_open, shot.newest) = (false, None);
    }
}
