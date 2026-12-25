//! CPU load per core, sampled only while read.

use std::ffi::c_int;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use server::lock::LockExt;

use super::live::CoreLoad;
use super::{Plat, thread};

use crate::crash;
use crate::period::{LOAD_GAP, LOAD_REST, LOAD_WATCHED, LOAD_WINDOW};

/// The lowest priority a thread can have.
const IDLE_PRIORITY: c_int = 0x3F;
const SAMPLER_STACK_BYTES: usize = 0x8000;
/// Cores the app may sample; the system keeps core 1.
const NEW_3DS_CORES: [c_int; 3] = [0, 2, 3];
const OLD_3DS_CORES: [c_int; 1] = [0];
/// The system's core: listed, never measured.
const SYSTEM_CORE: c_int = 1;
/// Loads are kept in thousandths.
const FULL_LOAD: u32 = 1000;
/// Samples averaged over, about a second.
const SMOOTHING_SAMPLES: u32 = 4;

/// What the sampling threads share with readers.
struct Shared {
    began: Instant,
    /// When the result was last read, in milliseconds since `began`.
    read_ms: AtomicU32,
    /// Set once the readings went unread; the threads end.
    is_stopped: AtomicBool,
}

/// One sampled core and its load in thousandths.
struct Sampled {
    core: c_int,
    load: Arc<AtomicU32>,
}

struct Load {
    shared: Arc<Shared>,
    cores: Vec<Sampled>,
}

static LOAD: Mutex<Option<Load>> = Mutex::new(None);

fn sample(shared: &Shared, out: &AtomicU32) {
    loop {
        let slept = Instant::now();
        std::thread::sleep(LOAD_REST);
        let woke = Instant::now();
        let read_ms = shared.read_ms.load(Ordering::Relaxed);
        let unread = (woke.duration_since(shared.began).as_millis() as u32).saturating_sub(read_ms);
        if u128::from(unread) > LOAD_WATCHED.as_millis() || shared.is_stopped.load(Ordering::Relaxed) {
            shared.is_stopped.store(true, Ordering::Relaxed);
            return;
        }
        // Waking late means others held the core.
        let late = woke.duration_since(slept).saturating_sub(LOAD_REST);
        let (mut kept, mut last) = (late, woke);
        while last.duration_since(woke) < LOAD_WINDOW {
            let now = Instant::now();
            let gap = now.duration_since(last);
            if gap > LOAD_GAP {
                kept += gap;
            }
            last = now;
        }
        let whole = late + last.duration_since(woke);
        let full = u128::from(FULL_LOAD);
        let now = (kept.as_micros() * full / whole.as_micros().max(1)).min(full) as u32;
        let average = (out.load(Ordering::Relaxed) * (SMOOTHING_SAMPLES - 1) + now) / SMOOTHING_SAMPLES;
        out.store(average, Ordering::Relaxed);
    }
}

impl Load {
    /// One sampling thread per core the app may use.
    fn start(is_new_3ds: bool) -> Load {
        let began = Instant::now();
        let shared = Arc::new(Shared { began, read_ms: AtomicU32::new(0), is_stopped: AtomicBool::new(false) });
        let wanted: &[c_int] = if is_new_3ds { &NEW_3DS_CORES } else { &OLD_3DS_CORES };
        let start = |core: &c_int| {
            let load = Arc::new(AtomicU32::new(0));
            let (shared, out) = (shared.clone(), load.clone());
            let run = Box::new(move || {
                crash::name_thread("load");
                sample(&shared, &out);
            });
            thread::spawn(*core, IDLE_PRIORITY, SAMPLER_STACK_BYTES, run).ok().map(|()| Sampled { core: *core, load })
        };
        let cores = wanted.iter().filter_map(start).collect();
        Load { shared, cores }
    }

    /// Whether every sampling thread has ended.
    fn has_ended(&self) -> bool {
        self.cores.is_empty() || self.shared.is_stopped.load(Ordering::Relaxed)
    }

    fn read(&self) -> Vec<CoreLoad> {
        let shared = &self.shared;
        shared.read_ms.store(shared.began.elapsed().as_millis() as u32, Ordering::Relaxed);
        let percent = |load: &AtomicU32| (load.load(Ordering::Relaxed) * 100 / FULL_LOAD) as u8;
        self.cores
            .iter()
            .map(|sampled| CoreLoad { core: sampled.core, percent: Some(percent(&sampled.load)) })
            .collect()
    }
}

impl Plat {
    /// Load of every core in order; restarts sampling.
    pub fn load(&self) -> Vec<CoreLoad> {
        let mut load = LOAD.locked();
        if load.as_ref().is_none_or(Load::has_ended) {
            *load = Some(Load::start(self.is_new_3ds));
        }
        let mut cores = load.as_ref().map_or_default(Load::read);
        let at = cores.iter().position(|core| core.core > SYSTEM_CORE).unwrap_or(cores.len());
        cores.insert(at, CoreLoad { core: SYSTEM_CORE, percent: None });
        cores
    }
}
