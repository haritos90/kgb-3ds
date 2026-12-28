//! Where an overtaken search ends.

use std::sync::atomic::AtomicUsize;

use super::*;
use crate::games::CHUNK_BYTES;
use crate::games::index::{Source, section};

/// A file overtaken as its second block is read.
struct Raising {
    overtaken: Overtaken,
    reads: Arc<AtomicUsize>,
}

impl FileRead for Raising {
    fn size(&self) -> u64 {
        u64::MAX
    }

    fn read_at(&mut self, _offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        if self.reads.fetch_add(1, Ordering::Relaxed) == 1 {
            self.overtaken.raise();
        }
        Ok(buffer.len())
    }
}

#[test]
fn an_overtaken_search_reads_no_further_block() {
    let (overtaken, reads) = (Overtaken::default(), Arc::<AtomicUsize>::default());
    let file = Box::new(Raising { overtaken: overtaken.clone(), reads: reads.clone() });
    let mut file = Stopping { file, overtaken };
    let ended = section(&mut Source::File(&mut file), 0, 10 * CHUNK_BYTES, 1, &mut vec![0; CHUNK_BYTES], |_, _| {});
    assert_eq!(ended.unwrap_err().kind(), io::ErrorKind::Interrupted);
    assert_eq!(reads.load(Ordering::Relaxed), 2);
}

#[test]
fn a_search_writes_nothing_and_opens_nothing_once_overtaken() {
    let (card, _, _) = crate::games::tests::indexed("search-card", crate::games::tests::fixture::table().as_bytes());
    let overtaken = Overtaken::default();
    let fs = SearchFs::new(Arc::new(card), overtaken.clone());
    let path = crate::storage::GAMES_INDEX_FILE;
    assert!(fs.open(path).is_ok());
    assert!(fs.create(path, None).is_err() && fs.append(path, None).is_err() && fs.remove_file(path).is_err());
    overtaken.raise();
    assert!(fs.open(path).is_err_and(|error| error.kind() == io::ErrorKind::Interrupted));
}
