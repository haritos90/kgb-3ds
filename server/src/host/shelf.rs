//! The card files a stand-in title manager makes.

use std::path::{Path, PathBuf};
use std::{fs, io};

/// When a content's file gets its full size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Making {
    /// Never: it grows with its bytes.
    Grows,
    /// At its first byte.
    Whole,
    /// With all the others, at the first one's first byte.
    AllAtOnce,
}

impl Making {
    pub const ALL: [Making; 3] = [Making::Grows, Making::Whole, Making::AllAtOnce];
}

/// Where the next packages' contents land on the card.
pub struct Shelf {
    /// The card's folder, which holds `total` bytes at most.
    pub root: PathBuf,
    pub total: u64,
    pub cluster: u64,
    /// Where the first content begins in the package.
    pub start: u64,
    pub sizes: Vec<u64>,
    pub making: Making,
}

/// Whole clusters that all under `path` holds, in bytes.
pub fn held(path: &Path, cluster: u64) -> u64 {
    let each = |entry: fs::DirEntry| match entry.metadata() {
        Ok(meta) if meta.is_dir() => cluster + held(&entry.path(), cluster),
        Ok(meta) => meta.len().next_multiple_of(cluster),
        Err(_) => 0,
    };
    fs::read_dir(path).map_or(0, |list| list.filter_map(Result::ok).map(each).sum())
}

impl Shelf {
    fn folder(&self) -> PathBuf {
        self.root.join("Nintendo 3DS")
    }

    /// Stores the package's bytes from `at` on, as files.
    pub(super) fn put(&self, at: u64, bytes: u64) -> io::Result<()> {
        let (end, mut begin) = (at + bytes, self.start);
        fs::create_dir_all(self.folder())?;
        for (n, size) in self.sizes.iter().enumerate() {
            let is_all = self.making == Making::AllAtOnce && at <= self.start && end > self.start;
            let written = end.saturating_sub(begin).min(*size);
            if is_all || (written > 0 && begin + size > at) {
                let path = self.folder().join(format!("{n:08x}.app"));
                let file = fs::File::options().create(true).append(true).open(path)?;
                let made = if self.making == Making::Grows { written } else { *size };
                let before = file.metadata()?.len();
                let whole = |size: u64| size.next_multiple_of(self.cluster);
                if held(&self.root, self.cluster) + whole(made.max(before)) - whole(before) > self.total {
                    return Err(io::ErrorKind::StorageFull.into());
                }
                file.set_len(made.max(before))?;
            }
            begin += size;
        }
        Ok(())
    }

    /// Removes the files of a package that did not finish.
    pub(super) fn clear(&self) {
        fs::remove_dir_all(self.folder()).ok();
    }
}
