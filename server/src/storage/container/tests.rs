use std::io;

use super::*;

const BLOCK: usize = 0x200;
/// Where the partition starts, after both tables.
const PART: usize = 0x1000;
const TABLES: [usize; 2] = [0x200, 0x400];
/// The container's levels, inside the partition.
const COPIES: usize = 0x100;

/// A file in memory.
pub(crate) struct Memory(pub Vec<u8>);

impl FileRead for Memory {
    fn size(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let from = usize::try_from(offset).unwrap().min(self.0.len());
        let length = buffer.len().min(self.0.len() - from);
        buffer[..length].copy_from_slice(&self.0[from..from + length]);
        Ok(length)
    }
}

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}

fn put_pair(bytes: &mut [u8], at: usize, first: u64, second: u64) {
    put(bytes, at, &first.to_le_bytes());
    put(bytes, at + 8, &second.to_le_bytes());
}

fn put_level(bytes: &mut [u8], at: usize, (place, size): (usize, usize), log: u32) {
    put_pair(bytes, at, place as u64, size as u64);
    put(bytes, at + 16, &log.to_le_bytes());
}

/// A small file system, with `name` in `runs` of blocks.
fn files(name: &str, content: &[u8], runs: &[(usize, usize)]) -> Vec<u8> {
    let blocks = content.len().div_ceil(BLOCK) + 8;
    let mut data = vec![0; BLOCK + blocks * BLOCK];
    put(&mut data, 0, FILES_MAGIC);
    put(&mut data, 0x8, &0x20_u64.to_le_bytes());
    put(&mut data, 0x24, &(BLOCK as u32).to_le_bytes());
    put_pair(&mut data, 0x48, 0x100, blocks as u64);
    put(&mut data, 0x58, &(BLOCK as u64).to_le_bytes());
    // The table of files takes block 1 and holds one.
    for (at, value) in [(0x78, 1), (0x7C, 1), (0x80, 1)] {
        put(&mut data, at, &u32::to_le_bytes(value));
    }
    let entry = 2 * BLOCK + ENTRY_BYTES;
    put(&mut data, entry + 4, name.as_bytes());
    put(&mut data, entry + 0x1C, &(runs[0].0 as u32).to_le_bytes());
    put(&mut data, entry + 0x20, &(content.len() as u64).to_le_bytes());
    let mut chunks = content.chunks(BLOCK);
    for (at, (first, last)) in runs.iter().enumerate() {
        let next = runs.get(at + 1).map_or(0, |(next, _)| *next as u32 + 1);
        let long = if last > first { LINK_FLAG } else { 0 };
        put(&mut data, 0x100 + (first + 1) * 8 + 4, &(next | long).to_le_bytes());
        if last > first {
            put(&mut data, 0x100 + (first + 2) * 8 + 4, &(*last as u32 + 1).to_le_bytes());
        }
        for (block, chunk) in (*first..=*last).zip(&mut chunks) {
            put(&mut data, BLOCK + block * BLOCK, chunk);
        }
    }
    data
}

/// A container of `data` whose current blocks alternate copies.
fn container(data: &[u8]) -> Vec<u8> {
    let hashes: Vec<u8> = data.chunks(BLOCK).flat_map(|block| Sha256::digest(block).to_vec()).collect();
    let data_at = hashes.len().next_multiple_of(BLOCK);
    let mut current = hashes.clone();
    current.resize(data_at, 0);
    current.extend(data);
    let blocks = current.len() / BLOCK;
    let words = blocks.div_ceil(32);
    let mut bitmap = vec![0; words * 4];
    for block in (1..blocks).step_by(2) {
        let at = block / 32 * 4;
        let word = u32_le(&bitmap, at).unwrap() | 1 << (31 - block % 32);
        put(&mut bitmap, at, &word.to_le_bytes());
    }
    let mut part = vec![0; COPIES + 2 * current.len()];
    // The first bitmap's second copy takes the second one's second.
    put(&mut part, 0x4, &(1_u32 << 31).to_le_bytes());
    put(&mut part, 0x10 + bitmap.len(), &bitmap);
    for (block, bytes) in current.chunks(BLOCK).enumerate() {
        let (now, old) = (block % 2, 1 - block % 2);
        put(&mut part, COPIES + now * current.len() + block * BLOCK, bytes);
        put(&mut part, COPIES + old * current.len() + block * BLOCK, &vec![0xEE; bytes.len()]);
    }

    let mut entry = vec![0; 0x44 + 0x78 + 0x50];
    put(&mut entry, 0, TABLE_MAGIC);
    put_pair(&mut entry, 0x8, 0x44, 0x78);
    put_pair(&mut entry, 0x18, 0xBC, 0x50);
    entry[0x39] = 1;
    put(&mut entry, 0x44, HASHES_MAGIC);
    put_level(&mut entry, 0x44 + 0x10 + 2 * LEVEL_BYTES, (0, hashes.len()), 9);
    put_level(&mut entry, 0x44 + 0x10 + 3 * LEVEL_BYTES, (data_at, data.len()), 9);
    put(&mut entry, 0xBC, COPIES_MAGIC);
    put_level(&mut entry, 0xBC + 0x8, (0, 4), 0);
    put_level(&mut entry, 0xBC + 0x8 + LEVEL_BYTES, (0x10, bitmap.len()), 7);
    put_level(&mut entry, 0xBC + 0x8 + 2 * LEVEL_BYTES, (COPIES, current.len()), 9);

    let mut whole = vec![0; PART];
    whole.extend(&part);
    // The first table is an older one.
    put(&mut whole, TABLES[0], &vec![0x11; entry.len()]);
    put(&mut whole, TABLES[1], &entry);
    let mut head = vec![0; HEAD_BYTES];
    put(&mut head, 0, HEAD_MAGIC);
    put_pair(&mut head, 0x10, TABLES[0] as u64, TABLES[1] as u64);
    put(&mut head, 0x20, &(entry.len() as u64).to_le_bytes());
    put_pair(&mut head, 0x28, 0, entry.len() as u64);
    put_pair(&mut head, 0x48, PART as u64, part.len() as u64);
    put(&mut head, 0x6C, &Sha256::digest(&entry));
    put(&mut whole, HEAD_AT as usize, &head);
    whole
}

/// A container with `content` as `name`, in two runs.
pub(crate) fn holding(name: &str, content: &[u8]) -> Vec<u8> {
    let blocks = content.len().div_ceil(BLOCK).max(3);
    container(&files(name, content, &[(4, 2 + blocks), (2, 2)]))
}

fn content() -> Vec<u8> {
    (0..5 * BLOCK + 40).map(|at| (at / 7) as u8).collect()
}

fn told(bytes: Vec<u8>, name: &str, length: usize) -> String {
    match read_file(&mut Memory(bytes), name, length) {
        Ok((read, size)) => format!("{} of {size}", read.len()),
        Err(unread) => unread.to_string(),
    }
}

#[test]
fn a_file_is_read_through_its_blocks_its_copies_and_its_hashes() {
    let content = content();
    let whole = holding("Tiles.dat", &content);
    for length in [1, BLOCK, 3 * BLOCK + 9, content.len()] {
        let (read, size) = read_file(&mut Memory(whole.clone()), "Tiles.dat", length).unwrap();
        assert!(read == content[..length] && size == content.len() as u64, "{length}");
    }
    assert_eq!(told(whole.clone(), "Tiles", 1), "format NoFile");
    assert_eq!(told(whole, "Tiles.dat", content.len() + 1), "format FileSize");
}

#[test]
fn a_changed_block_or_table_is_no_answer() {
    let whole = holding("Tiles.dat", &content());
    // Every block, one at a time.
    let mut noticed = 0;
    for at in (PART + COPIES..whole.len()).step_by(BLOCK) {
        let mut damaged = whole.clone();
        damaged[at + 5] ^= 1;
        let told = told(damaged, "Tiles.dat", content().len());
        assert!(told == "hash Data" || told == format!("{0} of {0}", content().len()), "{at:#x}: {told}");
        noticed += usize::from(told == "hash Data");
    }
    assert!(noticed >= 8, "the file's blocks, its links and its table: {noticed}");
    let mut damaged = whole;
    damaged[TABLES[1] + 0x20] ^= 1;
    assert_eq!(told(damaged, "Tiles.dat", 1), "hash Table");
}

#[test]
fn another_format_or_a_cut_file_is_no_answer() {
    let whole = holding("Tiles.dat", &content());
    for at in [0, 4, 8] {
        let mut other = whole.clone();
        other[HEAD_AT as usize + at] ^= 1;
        assert_eq!(told(other, "Tiles.dat", 1), "format Header", "{at}");
    }
    for length in [0, 0x150, 0x300, PART + 0x20, whole.len() - 1] {
        let cut = told(whole[..length].to_vec(), "Tiles.dat", content().len());
        assert!(cut.starts_with("closed") || cut.starts_with("format"), "{length:#x}: {cut}");
    }
}

/// `whole` with its table changed, and a hash that agrees.
fn retold(whole: &[u8], at: usize, value: &[u8]) -> Vec<u8> {
    let (mut whole, size) = (whole.to_vec(), 0x44 + 0x78 + 0x50);
    put(&mut whole, TABLES[1] + at, value);
    let hash = Sha256::digest(&whole[TABLES[1]..TABLES[1] + size]);
    put(&mut whole, HEAD_AT as usize + 0x6C, &hash);
    whole
}

#[test]
fn no_size_or_place_leads_outside_the_container() {
    let whole = holding("Tiles.dat", &content());
    let huge = [u64::MAX, u64::MAX / 2, 1 << 40, whole.len() as u64];
    // Each place and size that the table names.
    let trees = [0x8, 0x10, 0x18, 0x20].into_iter();
    let levels = [0x84, 0x9C, 0xC4, 0xDC, 0xF4].into_iter().flat_map(|level| [level, level + 8]);
    for at in trees.chain(levels) {
        for value in huge {
            let told = told(retold(&whole, at, &value.to_le_bytes()), "Tiles.dat", content().len());
            assert!(told.starts_with("format"), "{at:#x} {value:#x}: {told}");
        }
    }
    // The same in the file system, whose hashes agree.
    for at in [0x8, 0x48, 0x58] {
        for value in huge {
            let mut data = files("Tiles.dat", &content(), &[(4, 8), (2, 2)]);
            put(&mut data, at, &value.to_le_bytes());
            let told = told(container(&data), "Tiles.dat", content().len());
            assert!(told.starts_with("format"), "{at:#x} {value:#x}: {told}");
        }
    }
    for at in [0x24, 0x78, 0x7C, 2 * BLOCK + ENTRY_BYTES + 0x1C, 0x100 + 5 * 8 + 4, 0x100 + 6 * 8 + 4] {
        let mut data = files("Tiles.dat", &content(), &[(4, 8), (2, 2)]);
        put(&mut data, at, &0x7FFF_FFF0_u32.to_le_bytes());
        let told = told(container(&data), "Tiles.dat", content().len());
        assert!(told.starts_with("format") || at == 0x7C, "{at:#x}: {told}");
    }
}

#[test]
fn a_chain_that_leads_back_ends() {
    let mut data = files("Tiles.dat", &content()[..3 * BLOCK], &[(4, 4), (5, 5)]);
    // Its last block names its first; its size ends it.
    put(&mut data, 0x100 + 6 * 8 + 4, &5_u32.to_le_bytes());
    let told = told(container(&data), "Tiles.dat", 3 * BLOCK);
    assert_eq!(told, format!("{0} of {0}", 3 * BLOCK));
}
