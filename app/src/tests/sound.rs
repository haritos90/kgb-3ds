//! Sound for tests: songs, and output that never plays on.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use server::music::Frame;
use server::music::player::Output;
use server::music::ring::BLOCK_FRAMES;
use sha2::{Digest, Sha256};

use super::slow_fs::Gate;
use crate::app::App;

/// Long enough for a sound thread that is not stuck.
pub const WAIT: Duration = Duration::from_secs(5);

/// Simulated lid, headphone and sound output tracking for tests.
pub struct State {
    pub is_lid_closed: AtomicBool,
    pub has_headphones: AtomicBool,
    pub opens: AtomicUsize,
    pub live: Arc<AtomicUsize>,
    pub panic_once: AtomicBool,
    pub clear_gate: Arc<Gate>,
    pub open_gate: Arc<Gate>,
    pub lid_refreshes: AtomicUsize,
}

impl Default for State {
    fn default() -> State {
        State {
            is_lid_closed: AtomicBool::new(false),
            has_headphones: AtomicBool::new(false),
            opens: AtomicUsize::new(0),
            live: Arc::default(),
            panic_once: AtomicBool::new(false),
            clear_gate: Arc::new(Gate::open()),
            open_gate: Arc::new(Gate::open()),
            lid_refreshes: AtomicUsize::new(0),
        }
    }
}

impl State {
    pub fn open(&self) -> Box<dyn Output> {
        self.open_gate.pass();
        self.opens.fetch_add(1, Ordering::AcqRel);
        assert!(!self.panic_once.swap(false, Ordering::AcqRel), "simulated sound panic");
        Box::new(Tracked::new(self.live.clone(), self.clear_gate.clone()))
    }

    pub fn refresh_lid_now(&self) -> bool {
        self.lid_refreshes.fetch_add(1, Ordering::AcqRel);
        !self.is_lid_closed.load(Ordering::Acquire)
    }
}

/// Takes every block and tracks live count until dropped.
pub struct Tracked {
    block: Vec<Frame>,
    live: Arc<AtomicUsize>,
    clear_gate: Arc<Gate>,
}

impl Tracked {
    pub fn new(live: Arc<AtomicUsize>, clear_gate: Arc<Gate>) -> Tracked {
        live.fetch_add(1, Ordering::AcqRel);
        Tracked { block: vec![[0; 2]; BLOCK_FRAMES], live, clear_gate }
    }
}

impl Drop for Tracked {
    fn drop(&mut self) {
        self.live.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Output for Tracked {
    fn block(&mut self, _: usize) -> &mut [Frame] {
        &mut self.block
    }

    fn queue(&mut self, _: usize, _: usize) -> bool {
        true
    }

    fn is_done(&self, _: usize) -> bool {
        false
    }

    fn heard(&self) -> usize {
        0
    }

    fn set_rate(&mut self, _: u32) {}

    fn set_paused(&mut self, _: bool) {}

    fn set_volume(&mut self, _: f32) {}

    fn clear(&mut self) {
        self.clear_gate.pass();
    }
}

/// A WAV file: one second of 8000 silent frames.
pub fn wav() -> Vec<u8> {
    let data = vec![0u8; 16_000];
    let mut fmt = Vec::new();
    for field in [1u16.to_le_bytes(), 1u16.to_le_bytes()] {
        fmt.extend(field);
    }
    fmt.extend(8000u32.to_le_bytes());
    fmt.extend(16_000u32.to_le_bytes());
    fmt.extend(2u16.to_le_bytes());
    fmt.extend(16u16.to_le_bytes());
    let mut body = b"WAVEfmt ".to_vec();
    body.extend((fmt.len() as u32).to_le_bytes());
    body.extend(fmt);
    body.extend(b"data");
    body.extend((data.len() as u32).to_le_bytes());
    body.extend(data);
    let mut file = b"RIFF".to_vec();
    file.extend((body.len() as u32).to_le_bytes());
    file.extend(body);
    file
}

/// Minimal valid DSP1 firmware with SHA-256 hash.
pub fn firmware() -> Vec<u8> {
    let total = 0x400usize;
    let mut bytes = vec![0u8; total];
    bytes[0x100..0x104].copy_from_slice(b"DSP1");
    bytes[0x104..0x108].copy_from_slice(&(total as u32).to_le_bytes());
    bytes[0x10D] = 1;
    bytes[0x10E] = 1;
    let data = 0x300usize;
    let size = 0x100usize;
    for (slot, byte) in bytes[data..data + size].iter_mut().enumerate() {
        *byte = (slot * 7 % 251) as u8;
    }
    bytes[0x120..0x124].copy_from_slice(&(data as u32).to_le_bytes());
    bytes[0x128..0x12C].copy_from_slice(&(size as u32).to_le_bytes());
    let digest = Sha256::digest(&bytes[data..data + size]);
    bytes[0x130..0x150].copy_from_slice(&digest);
    bytes
}

/// The player took every command, seen with lid open.
pub fn settled(app: &App) {
    for _ in 0..2 {
        app.music.settle(WAIT);
        app.music.follow(app, false, true);
    }
}
