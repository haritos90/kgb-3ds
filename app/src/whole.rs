//! Whole files and folder chains on any card.

use std::io;

use server::card;
use server::platform::Fs;

/// The most bytes a note the app leaves itself holds.
const NOTE_BYTES_MAX: u64 = 0x1000;

/// A kept note's text; none when missing, unreadable or larger.
pub fn note(fs: &dyn Fs, path: &str) -> Option<String> {
    let bytes = card::read_capped(fs, path, NOTE_BYTES_MAX).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Whole files at once, and folders down a path.
pub trait FsExt: Fs {
    /// Tests only: it trusts the size the card states.
    #[cfg(test)]
    fn read_all(&self, path: &str) -> io::Result<Vec<u8>> {
        let mut file = self.open(path)?;
        let mut buffer = vec![0; file.size() as usize];
        let mut at = 0;
        while at < buffer.len() {
            let n = file.read_at(at as u64, &mut buffer[at..])?;
            if n == 0 {
                break;
            }
            at += n;
        }
        buffer.truncate(at);
        Ok(buffer)
    }

    fn write_all(&self, path: &str, data: &[u8]) -> io::Result<()> {
        let mut file = self.create(path, None)?;
        file.write(data)?;
        file.finish()
    }

    /// Makes `path` and each missing folder above it.
    fn mkdirs(&self, path: &str) -> io::Result<()> {
        let ends = path.match_indices('/').skip(1).map(|(at, _)| at).chain([path.len()]);
        ends.map(|end| &path[..end]).filter(|dir| self.stat(dir).is_err()).try_for_each(|dir| self.mkdir(dir))
    }
}

impl<T: Fs + ?Sized> FsExt for T {}
