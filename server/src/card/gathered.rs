//! Small writes gathered into blocks aligned on the card.

use std::io;

use super::{BUFFER_SIZE, Buffer};
use crate::platform::FileWrite;

/// A new file; the card is slow at unaligned writes.
pub struct Gathered<'a> {
    file: &'a mut (dyn FileWrite + 'a),
    /// Taken once bytes have to wait.
    block: Option<Buffer>,
    held: usize,
}

impl<'a> Gathered<'a> {
    pub fn new(file: &'a mut (dyn FileWrite + 'a)) -> Gathered<'a> {
        Gathered { file, block: None, held: 0 }
    }

    pub fn write(&mut self, mut bytes: &[u8]) -> io::Result<()> {
        while !bytes.is_empty() {
            if self.held == 0 && bytes.len() >= BUFFER_SIZE {
                let (whole, rest) = bytes.split_at(bytes.len() - bytes.len() % BUFFER_SIZE);
                self.file.write(whole)?;
                bytes = rest;
                continue;
            }
            let block = match &mut self.block {
                Some(block) => block,
                empty => empty.insert(Buffer::try_new()?),
            };
            let (now, rest) = bytes.split_at(bytes.len().min(BUFFER_SIZE - self.held));
            block[self.held..self.held + now.len()].copy_from_slice(now);
            self.held += now.len();
            bytes = rest;
            if self.held == BUFFER_SIZE {
                self.file.write(block)?;
                self.held = 0;
            }
        }
        Ok(())
    }

    /// Writes what still waits.
    pub fn finish(self) -> io::Result<()> {
        match &self.block {
            Some(block) if self.held > 0 => self.file.write(&block[..self.held]),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A file in memory.
    #[derive(Default)]
    pub(crate) struct Kept {
        pub bytes: Vec<u8>,
        /// Where each write started.
        pub starts: Vec<usize>,
    }

    impl FileWrite for Kept {
        fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
            self.starts.push(self.bytes.len());
            self.bytes.extend_from_slice(bytes);
            Ok(())
        }

        fn finish(self: Box<Self>) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn pieces_of_any_size_arrive_whole_in_aligned_writes() {
        let bytes: Vec<u8> = (0..5 * BUFFER_SIZE + 77).map(|at| (at % 251) as u8).collect();
        for sizes in [vec![54, 1200], vec![1], vec![BUFFER_SIZE], vec![3 * BUFFER_SIZE + 5, 9], vec![bytes.len()]] {
            let (mut kept, mut rest) = (Kept::default(), &bytes[..]);
            let mut gathered = Gathered::new(&mut kept);
            for size in sizes.iter().cycle() {
                let (now, after) = rest.split_at(rest.len().min(*size));
                gathered.write(now).unwrap();
                rest = after;
                if rest.is_empty() {
                    break;
                }
            }
            gathered.finish().unwrap();
            assert!(kept.bytes == bytes, "{sizes:?}");
            assert!(kept.starts.iter().all(|start| start % BUFFER_SIZE == 0), "{sizes:?}: {:?}", kept.starts);
            assert!(kept.starts.len() <= 6, "{sizes:?}: {:?}", kept.starts);
        }
    }

    #[test]
    fn nothing_written_makes_no_write() {
        let mut kept = Kept::default();
        Gathered::new(&mut kept).finish().unwrap();
        assert!(kept.starts.is_empty());
    }
}
