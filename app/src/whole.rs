//! Whole files and folder chains on any card.

use std::io;

use server::platform::Fs;

/// Whole files at once, and folders down a path.
pub trait FsExt: Fs {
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
