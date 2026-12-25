//! Files on a card that fills up, without their zeros.

use std::io::{self, Seek, SeekFrom, Write};
use std::path::PathBuf;

use super::Card;
use crate::host::held;
use crate::platform::FileWrite;

/// A sparse file that ends where the card is full.
pub struct File {
    root: PathBuf,
    total: u64,
    cluster: u64,
    inner: std::fs::File,
    at: u64,
    /// Bytes the card holds for it.
    held: u64,
}

impl File {
    /// `path` from `at`, made at `size` when one is given.
    pub fn open(card: &Card, total: u64, path: &str, (at, size): (u64, Option<u64>)) -> io::Result<Box<dyn FileWrite>> {
        let to = card.root.join(path.trim_start_matches('/'));
        let inner = std::fs::File::options().write(true).create(true).truncate(at == 0).open(to)?;
        let mut made = File { root: card.root.clone(), total, cluster: card.cluster.unwrap_or(1), inner, at, held: at };
        made.grow(size.unwrap_or(0))?;
        Ok(Box::new(made))
    }

    fn grow(&mut self, end: u64) -> io::Result<()> {
        if end > self.held {
            let whole = |size: u64| size.next_multiple_of(self.cluster);
            if held(&self.root, self.cluster) + whole(end) - whole(self.held) > self.total {
                return Err(io::ErrorKind::StorageFull.into());
            }
            self.inner.set_len(end)?;
            self.held = end;
        }
        Ok(())
    }
}

impl FileWrite for File {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        let end = self.at + buffer.len() as u64;
        self.grow(end)?;
        if buffer.first().is_some_and(|byte| *byte != 0) {
            self.inner.seek(SeekFrom::Start(self.at))?;
            self.inner.write_all(buffer)?;
        }
        self.at = end;
        Ok(())
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for File {
    fn drop(&mut self) {
        self.inner.set_len(self.at).unwrap();
    }
}
