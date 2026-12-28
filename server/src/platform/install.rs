//! Installing a package block by block.

use std::io;

use super::Media;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Package {
    Cia,
    Ticket,
}

/// How an install handles an already-installed title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallMode {
    /// Deletes an existing copy first.
    Replace,
    /// Installs over an existing SD title, keeping its save.
    Overwrite,
}

pub trait InstallSink: Send {
    /// Takes all of `buffer`, or may be called again.
    fn write(&mut self, buffer: &[u8]) -> io::Result<()>;
    fn finish(self: Box<Self>) -> io::Result<()>;
    fn cancel(self: Box<Self>);
}

/// The block size the title manager is given.
pub const INSTALL_BLOCK: usize = 0x20000;

/// Whole blocks from the package's start; AM rejects other sizes.
pub struct Blocks {
    inner: Box<dyn InstallSink>,
    block: Vec<u8>,
}

impl Blocks {
    pub fn new(inner: Box<dyn InstallSink>) -> Blocks {
        Blocks { inner, block: Vec::with_capacity(INSTALL_BLOCK) }
    }
}

impl InstallSink for Blocks {
    fn write(&mut self, mut buffer: &[u8]) -> io::Result<()> {
        while !buffer.is_empty() {
            if self.block.is_empty() && buffer.len() >= INSTALL_BLOCK {
                self.inner.write(&buffer[..INSTALL_BLOCK])?;
                buffer = &buffer[INSTALL_BLOCK..];
                continue;
            }
            let take = (INSTALL_BLOCK - self.block.len()).min(buffer.len());
            self.block.extend_from_slice(&buffer[..take]);
            buffer = &buffer[take..];
            if self.block.len() == INSTALL_BLOCK {
                self.inner.write(&self.block)?;
                self.block.clear();
            }
        }
        Ok(())
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        let Blocks { mut inner, block } = *self;
        if !block.is_empty()
            && let Err(error) = inner.write(&block)
        {
            inner.cancel();
            return Err(error);
        }
        inner.finish()
    }

    fn cancel(self: Box<Self>) {
        self.inner.cancel();
    }
}

pub trait Installs: Send + Sync {
    /// True when the running app can be installed over itself.
    fn replaces_itself(&self) -> bool {
        false
    }
    /// Waits until a title may install, or tells why not.
    fn await_install(&self) -> io::Result<()> {
        Ok(())
    }
    /// Starts installing `title` on `media` using `mode`.
    fn begin_install(
        &self,
        package: Package,
        title: u64,
        media: Media,
        mode: InstallMode,
    ) -> io::Result<Box<dyn InstallSink>>;
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;

    struct TailFailSink {
        fail_on_write: usize,
        writes: AtomicUsize,
        finished: Arc<AtomicBool>,
        cancelled: Arc<AtomicBool>,
    }

    impl InstallSink for TailFailSink {
        fn write(&mut self, _buffer: &[u8]) -> io::Result<()> {
            if self.writes.fetch_add(1, Ordering::SeqCst) + 1 == self.fail_on_write {
                return Err(io::Error::from(io::ErrorKind::StorageFull));
            }
            Ok(())
        }

        fn finish(self: Box<Self>) -> io::Result<()> {
            self.finished.store(true, Ordering::SeqCst);
            Ok(())
        }

        fn cancel(self: Box<Self>) {
            self.cancelled.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn blocks_finish_cancels_inner_sink_when_tail_write_fails() {
        let finished = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::new(AtomicBool::new(false));
        let inner = Box::new(TailFailSink {
            fail_on_write: 2,
            writes: AtomicUsize::new(0),
            finished: finished.clone(),
            cancelled: cancelled.clone(),
        });
        let mut blocks = Box::new(Blocks::new(inner));
        blocks.write(&vec![0u8; INSTALL_BLOCK + 512]).unwrap();
        let err = blocks.finish().unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::StorageFull);
        assert!(!finished.load(Ordering::SeqCst));
        assert!(cancelled.load(Ordering::SeqCst));
    }
}
