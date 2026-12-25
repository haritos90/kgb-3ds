//! Shared buffers for whole blocks of a file.

use std::io;
use std::ops::{Deref, DerefMut};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::lock::LockExt;
use crate::platform::MEASURED_IO;

pub const BUFFER_SIZE: usize = 128 * 1024;
/// Spare buffers kept while a transfer runs: two uploads'.
const POOLED_BUFFERS: usize = 2 * (MEASURED_IO.queue as usize + 2);
/// Spare buffers kept while none runs.
const IDLE_BUFFERS: usize = 1;

static POOL: Mutex<Vec<Vec<u8>>> = Mutex::new(Vec::new());
static RUNNING: AtomicUsize = AtomicUsize::new(0);

/// A running transfer; the last to end trims the pool.
pub struct Running;
impl Running {
    pub fn start() -> Self {
        RUNNING.fetch_add(1, Ordering::AcqRel);
        Self
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        if RUNNING.fetch_sub(1, Ordering::AcqRel) == 1 {
            POOL.locked().truncate(IDLE_BUFFERS);
        }
    }
}

pub struct Buffer(Vec<u8>);
impl Default for Buffer {
    fn default() -> Self {
        Self(POOL.locked().pop().unwrap_or_else(|| vec![0; BUFFER_SIZE]))
    }
}
impl Buffer {
    /// One, or an error where no memory is left.
    pub fn try_new() -> io::Result<Buffer> {
        if let Some(spare) = POOL.locked().pop() {
            return Ok(Buffer(spare));
        }
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(BUFFER_SIZE)?;
        bytes.resize(BUFFER_SIZE, 0);
        Ok(Buffer(bytes))
    }
}
impl Deref for Buffer {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}
impl DerefMut for Buffer {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}
impl Drop for Buffer {
    fn drop(&mut self) {
        let mut pool = POOL.locked();
        let kept = if RUNNING.load(Ordering::Acquire) > 0 { POOLED_BUFFERS } else { IDLE_BUFFERS };
        if pool.len() < kept {
            pool.push(std::mem::take(&mut self.0));
        }
    }
}
