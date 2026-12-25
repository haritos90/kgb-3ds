//! The sound service: one channel and its wave buffers.

use std::ffi::c_int;
use std::io;
use std::mem::ManuallyDrop;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Instant;

use ctru::linear::LinearAllocator;
use ctru::services::ndsp::wave::{Status, Wave};
use ctru::services::ndsp::{AudioFormat, AudioMix, InterpolationType, Ndsp, OutputMode};
use ctru_sys::{DSP_FlushDataCache, ndspChnSetPaused, osIsHeadsetConnected};
use server::failure::Failure;
use server::lock::LockExt;
use server::music::Frame;
use server::music::player::Output;
use server::music::ring::{BLOCK_FRAMES, BLOCKS};

use super::linear;
use super::result::{check, from_ctru};
use crate::music::mix::{UNPAUSE_RAMP_STEPS, scaled_mix, stereo_gain};
use crate::period::{SOUND_CLEAR_POLL, SOUND_CLEAR_WAIT, SOUND_RAMP_PAUSE, SOUND_RAMP_STEP};
use crate::platform::Lifecycle;

const CHANNEL: u8 = 0;
/// Two 16-bit samples.
const FRAME_BYTES: usize = 4;

/// HOME and sleep wait while NDSP opens or closes.
static LIFECYCLE: Lifecycle = Lifecycle::here();
/// Guards cross-thread channel calls; true while NDSP is open.
static NDSP_STATE: Mutex<bool> = Mutex::new(false);
/// Paused by HOME or sleep, not yet told.
static IS_HELD: AtomicBool = AtomicBool::new(false);

type Buffer = Vec<u8, LinearAllocator>;

/// Stereo mix with a perceptual quadratic curve.
fn stereo_mix(level: f32) -> AudioMix {
    let gain = stereo_gain(level);
    let mut mix = AudioMix::zeroed();
    mix.set_front(gain, gain);
    mix
}

/// The channel's waves; frames are copied in before queueing.
pub struct Sound {
    waves: Vec<Wave<Buffer>>,
    staged: Vec<Frame>,
    mix: AudioMix,
    is_paused: bool,
    /// Taken only to close it.
    ndsp: Option<Ndsp>,
}

impl Sound {
    /// Opens the service, once HOME or sleep is over.
    pub fn open() -> io::Result<Sound> {
        LIFECYCLE.when_back(
            |is_closing| {
                if is_closing { Err(Failure::Closing.io(io::ErrorKind::Other)) } else { Sound::start() }
            },
        )
    }

    fn start() -> io::Result<Sound> {
        let mut ndsp = Ndsp::new().map_err(from_ctru)?;
        ndsp.set_output_mode(OutputMode::Stereo);
        let _linear = linear::hold().ok_or_else(|| Failure::Closing.io(io::ErrorKind::Other))?;
        let mut waves = Vec::with_capacity(BLOCKS);
        for _ in 0..BLOCKS {
            let mut buffer = Vec::new_in(LinearAllocator);
            buffer
                .try_reserve_exact(BLOCK_FRAMES * FRAME_BYTES)
                .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
            buffer.resize(BLOCK_FRAMES * FRAME_BYTES, 0);
            waves.push(Wave::new(buffer, AudioFormat::PCM16Stereo, false));
        }
        let mix = AudioMix::default();
        {
            let mut open = NDSP_STATE.locked();
            let mut channel = ndsp.channel(CHANNEL).map_err(|_| Failure::Failed.io(io::ErrorKind::Other))?;
            channel.reset();
            channel.set_format(AudioFormat::PCM16Stereo);
            channel.set_interpolation(InterpolationType::Polyphase);
            channel.set_mix(&mix);
            drop(channel);
            IS_HELD.store(false, Ordering::Release);
            *open = true;
        }
        let staged = vec![[0; 2]; BLOCK_FRAMES];
        Ok(Sound { waves, staged, mix, is_paused: false, ndsp: Some(ndsp) })
    }

    fn channel(&self) -> Option<ctru::services::ndsp::Channel<'_>> {
        self.ndsp.as_ref()?.channel(CHANNEL).ok()
    }

    /// Waits briefly for cleared waves to leave DSP DMA.
    fn wait_retired(&self) {
        let deadline = Instant::now() + SOUND_CLEAR_WAIT;
        while self.waves.iter().any(|wave| matches!(wave.status(), Status::Queued | Status::Playing)) {
            if Instant::now() >= deadline {
                break;
            }
            thread::sleep(SOUND_CLEAR_POLL);
        }
    }

    /// Ramps channel mix up after unpausing unless held.
    fn ramp_in(&mut self) {
        {
            let _guard = NDSP_STATE.locked();
            if IS_HELD.load(Ordering::Acquire) {
                return;
            }
            if let Some(mut channel) = self.channel() {
                channel.set_mix(&AudioMix::zeroed());
                channel.set_paused(false);
            }
        }
        self.is_paused = false;
        if self.mix == AudioMix::zeroed() {
            return;
        }
        for step in 1..=UNPAUSE_RAMP_STEPS {
            thread::sleep(SOUND_RAMP_STEP);
            let _guard = NDSP_STATE.locked();
            if IS_HELD.load(Ordering::Acquire) {
                if let Some(mut channel) = self.channel() {
                    channel.set_mix(&AudioMix::zeroed());
                }
                self.is_paused = true;
                return;
            }
            let ramped = AudioMix::from(scaled_mix(*self.mix.as_raw(), step, UNPAUSE_RAMP_STEPS));
            if let Some(mut channel) = self.channel() {
                channel.set_mix(&ramped);
            }
        }
    }
}

impl Output for Sound {
    fn block(&mut self, _: usize) -> &mut [Frame] {
        &mut self.staged
    }

    #[optimize(speed)]
    fn queue(&mut self, block: usize, frames: usize) -> bool {
        let Some(wave) = self.waves.get_mut(block) else { return false };
        let frames = frames.min(BLOCK_FRAMES);
        let Ok(bytes) = wave.get_buffer_mut() else { return false };
        let (cells, _) = bytes.as_chunks_mut::<FRAME_BYTES>();
        for (cell, [left, right]) in cells.iter_mut().zip(&self.staged[..frames]) {
            let ([l0, l1], [r0, r1]) = (left.to_le_bytes(), right.to_le_bytes());
            *cell = [l0, l1, r0, r1];
        }
        let length = (frames * FRAME_BYTES) as u32;
        // SAFETY: the wave's own buffer, `length` bytes within it.
        let flushed = check(unsafe { DSP_FlushDataCache(bytes.as_ptr().cast(), length) });
        // A failed flush risks a click; holding back would stall.
        flushed.ok();
        if wave.set_sample_count(frames).is_err() {
            return false;
        }
        let _guard = NDSP_STATE.locked();
        let channel = self.ndsp.as_ref().and_then(|ndsp| ndsp.channel(CHANNEL).ok());
        channel.is_some_and(|mut channel| channel.queue_wave(wave).is_ok())
    }

    fn is_done(&self, block: usize) -> bool {
        self.waves.get(block).is_some_and(|wave| wave.status() == Status::Done)
    }

    fn heard(&self) -> usize {
        let _guard = NDSP_STATE.locked();
        self.channel().map_or(0, |channel| channel.sample_position())
    }

    fn set_rate(&mut self, rate: u32) {
        let _guard = NDSP_STATE.locked();
        if let Some(mut channel) = self.channel() {
            channel.set_sample_rate(rate as f32);
        }
    }

    fn set_paused(&mut self, paused: bool) {
        if paused && !self.is_paused {
            {
                let _guard = NDSP_STATE.locked();
                if let Some(mut channel) = self.channel() {
                    channel.set_mix(&AudioMix::zeroed());
                }
            }
            thread::sleep(SOUND_RAMP_PAUSE);
            let _guard = NDSP_STATE.locked();
            if let Some(mut channel) = self.channel() {
                channel.set_paused(true);
            }
            self.is_paused = true;
        } else if paused {
            let _guard = NDSP_STATE.locked();
            if let Some(mut channel) = self.channel() {
                channel.set_paused(true);
            }
        } else if self.is_paused {
            self.ramp_in();
        } else {
            let _guard = NDSP_STATE.locked();
            if !IS_HELD.load(Ordering::Acquire)
                && let Some(mut channel) = self.channel()
            {
                channel.set_paused(false);
                channel.set_mix(&self.mix);
            }
        }
    }

    fn set_volume(&mut self, level: f32) {
        self.mix = stereo_mix(level);
        if !self.is_paused {
            let _guard = NDSP_STATE.locked();
            if let Some(mut channel) = self.channel() {
                channel.set_mix(&self.mix);
            }
        }
    }

    fn clear(&mut self) {
        if !self.is_paused {
            {
                let _guard = NDSP_STATE.locked();
                if let Some(mut channel) = self.channel() {
                    channel.set_mix(&AudioMix::zeroed());
                }
            }
            thread::sleep(SOUND_RAMP_PAUSE);
        }
        {
            let _guard = NDSP_STATE.locked();
            if let Some(mut channel) = self.channel() {
                channel.clear_queue();
            }
        }
        self.wait_retired();
        if !self.is_paused {
            let _guard = NDSP_STATE.locked();
            if let Some(mut channel) = self.channel() {
                channel.set_mix(&self.mix);
            }
        }
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        {
            let mut open = NDSP_STATE.locked();
            *open = false;
            if !self.is_paused
                && let Some(mut channel) = self.channel()
            {
                channel.set_mix(&AudioMix::zeroed());
            }
        }
        if !self.is_paused {
            thread::sleep(SOUND_RAMP_PAUSE);
        }
        {
            let _guard = NDSP_STATE.locked();
            if let Some(mut channel) = self.channel() {
                channel.clear_queue();
            }
        }
        self.wait_retired();
        let waves = std::mem::take(&mut self.waves);
        if let Some(_linear) = linear::hold() {
            drop(waves);
        } else {
            // Left behind, so that the service still closes.
            let _left = ManuallyDrop::new(waves);
        }
        LIFECYCLE.when_back(|_| drop(self.ndsp.take()));
    }
}

/// HOME or sleep takes over: pause the channel now.
pub fn suspend() {
    LIFECYCLE.suspend(|| {
        let open = NDSP_STATE.locked();
        if *open {
            // SAFETY: NDSP_STATE is locked and NDSP is open.
            unsafe { ndspChnSetPaused(c_int::from(CHANNEL), true) };
            IS_HELD.store(true, Ordering::Release);
        }
    });
}

/// The app is back, and libctru has woken the DSP.
pub fn resume() {
    LIFECYCLE.resume();
}

/// The app closes: sound may end, and not start.
pub fn close() {
    LIFECYCLE.close();
}

/// True once after HOME or sleep paused sound.
pub fn take_held() -> bool {
    IS_HELD.swap(false, Ordering::AcqRel)
}

/// Whether headphones are plugged in now.
pub fn has_headphones() -> bool {
    // SAFETY: reads shared memory; takes nothing.
    unsafe { osIsHeadsetConnected() }
}
