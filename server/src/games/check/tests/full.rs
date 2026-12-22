//! A card without room for the table or its index.

use super::*;
use crate::platform::{Entry, FileRead, FileWrite, Space};

/// A card that fills up as one file is written.
struct Small {
    fs: HostFs,
    full_at: String,
}

struct Filling;

impl FileWrite for Filling {
    fn write(&mut self, _: &[u8]) -> io::Result<()> {
        Err(io::ErrorKind::StorageFull.into())
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        Ok(())
    }
}

impl Fs for Small {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.fs.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.fs.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.fs.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let file = self.fs.create(path, size)?;
        if path == self.full_at { Ok(Box::new(Filling)) } else { Ok(file) }
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.fs.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.fs.mkdir(path)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.fs.remove_file(path)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.fs.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.fs.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.fs.space()
    }
}

#[test]
fn a_full_card_keeps_the_old_table_and_its_index() {
    for path in [GAMES_FILE, GAMES_INDEX_FILE] {
        let (fs, root) = card("check-full");
        Site::publishing(&fixture::table()).check(&fs).unwrap();
        let before = kept(&root);
        let small = Small { fs, full_at: crate::card::part_path(path) };
        let Err(Failure::NotSaved(fault)) = Site::publishing(&grown()).check(&small) else { panic!("kept {path}") };
        assert_eq!(fault.failure, Row::StorageFull, "{path}");
        assert!(kept(&root) == before && !has_part(&root), "{path}");
        assert!(matches!(find(&small), Ok(Found::Ready(_))), "{path}");
    }
}
