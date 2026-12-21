use std::iter;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// A RomFS image in memory that counts its reads.
struct Image {
    bytes: Vec<u8>,
    reads: Arc<AtomicUsize>,
}

impl FileRead for Image {
    fn size(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        let rest = self.bytes.get(offset as usize..).unwrap_or_default();
        let n = rest.len().min(buffer.len());
        buffer[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
}

/// `bytes` as an open file, for other tests.
pub(crate) fn file(bytes: Vec<u8>) -> Box<dyn FileRead> {
    Box::new(Image { bytes, reads: Arc::default() })
}

fn utf16(name: &str) -> Vec<u8> {
    name.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

fn words(list: &[u32]) -> Vec<u8> {
    list.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// Entries laid out in turn, each padded to four bytes.
fn offsets(fixed: usize, names: &[&str]) -> Vec<u32> {
    let sizes = names.iter().map(|name| (fixed + utf16(name).len()).div_ceil(4) * 4);
    sizes.scan(0, |at, size| Some(std::mem::replace(at, *at + size) as u32)).collect()
}

/// The first of `parents` after `from` equal to `parent`.
fn next(parents: &[usize], from: usize, parent: usize, offsets: &[u32]) -> u32 {
    parents.iter().enumerate().skip(from).find(|(_, candidate)| **candidate == parent).map_or(NONE, |(i, _)| offsets[i])
}

/// Folders by parent (the root is 0), files by folder.
pub(crate) fn image(folders: &[(&str, usize)], files: &[(&str, usize, &[u8])]) -> Vec<u8> {
    let names: Vec<&str> = iter::once("").chain(folders.iter().map(|folder| folder.0)).collect();
    let parents: Vec<usize> = iter::once(usize::MAX).chain(folders.iter().map(|folder| folder.1)).collect();
    let file_parents: Vec<usize> = files.iter().map(|file| file.1).collect();
    let folder_at = offsets(0x18, &names);
    let file_at = offsets(0x20, &files.iter().map(|file| file.0).collect::<Vec<_>>());
    let mut folder_table = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let parent = if i == 0 { 0 } else { folder_at[parents[i]] };
        let sibling = if i == 0 { NONE } else { next(&parents, i + 1, parents[i], &folder_at) };
        let link = [parent, sibling, next(&parents, 1, i, &folder_at), next(&file_parents, 0, i, &file_at), NONE];
        folder_table.extend(words(&link));
        folder_table.extend(words(&[utf16(name).len() as u32]));
        folder_table.extend(utf16(name));
        folder_table.resize(folder_table.len().div_ceil(4) * 4, 0);
    }
    let mut data = Vec::new();
    let mut file_table = Vec::new();
    for (i, (name, parent, bytes)) in files.iter().enumerate() {
        file_table.extend(words(&[folder_at[*parent], next(&file_parents, i + 1, *parent, &file_at)]));
        file_table.extend((data.len() as u64).to_le_bytes());
        file_table.extend((bytes.len() as u64).to_le_bytes());
        file_table.extend(words(&[NONE, utf16(name).len() as u32]));
        file_table.extend(utf16(name));
        file_table.resize(file_table.len().div_ceil(4) * 4, 0);
        data.extend_from_slice(bytes);
        data.resize(data.len().div_ceil(16) * 16, 0);
    }
    let folders_at = HEADER_BYTES as u32 + 8;
    let files_at = folders_at + folder_table.len() as u32;
    let data_at = (files_at + file_table.len() as u32).div_ceil(16) * 16;
    let header = [HEADER_BYTES as u32, 0x28, 4, folders_at, folder_table.len() as u32, 0x2C, 4, files_at];
    let mut bytes = words(&header);
    bytes.extend(words(&[file_table.len() as u32, data_at, NONE, NONE]));
    bytes.extend(folder_table);
    bytes.extend(file_table);
    bytes.resize(data_at as usize, 0);
    bytes.extend(data);
    bytes
}

fn sample() -> Vec<u8> {
    let folders = [("a", 0), ("b", 0), ("deep", 1)];
    let files: [(&str, usize, &[u8]); 4] =
        [("top.txt", 0, b"abc"), ("日本.txt", 0, b"nihon"), ("x.bin", 1, b"hello"), ("y.bin", 3, &[7; 40])];
    image(&folders, &files)
}

fn romfs(bytes: Vec<u8>) -> (RomFs, Arc<AtomicUsize>) {
    let reads = Arc::new(AtomicUsize::new(0));
    (RomFs::new(Box::new(Image { bytes, reads: reads.clone() })), reads)
}

fn names(fs: &RomFs, path: &str) -> Vec<(String, bool, u64)> {
    let mut found = Vec::new();
    fs.list(path, &mut |entry| {
        found.push((entry.name, entry.is_folder, entry.size));
        true
    })
    .unwrap();
    found
}

fn read(fs: &RomFs, path: &str) -> Vec<u8> {
    let mut file = fs.open(path).unwrap();
    let mut bytes = vec![0; file.size() as usize];
    read_exact_at(file.as_mut(), 0, &mut bytes).unwrap();
    bytes
}

#[test]
fn lists_folders_before_files_and_reads_the_tree_once() {
    let (fs, reads) = romfs(sample());
    assert_eq!(reads.load(Ordering::Relaxed), 0);
    let root = names(&fs, "/");
    let expected = [("a", true, 0), ("b", true, 0), ("top.txt", false, 3), ("日本.txt", false, 5)];
    assert_eq!(root, expected.map(|(n, is_folder, size)| (n.to_string(), is_folder, size)));
    let after_first = reads.load(Ordering::Relaxed);
    assert_eq!(names(&fs, "/a"), [("deep".to_string(), true, 0), ("x.bin".to_string(), false, 5)]);
    assert!(names(&fs, "/b").is_empty());
    assert_eq!(reads.load(Ordering::Relaxed), after_first);
    let mut first = Vec::new();
    fs.list("/", &mut |entry| {
        first.push(entry.name);
        false
    })
    .unwrap();
    assert_eq!(first, ["a"]);
}

#[test]
fn finds_paths_and_reads_files_inside_their_bounds() {
    let (fs, _) = romfs(sample());
    assert!(fs.stat("/").unwrap().is_folder && fs.stat("/a/deep").unwrap().is_folder);
    let file = fs.stat("/a/deep/y.bin").unwrap();
    assert_eq!((file.name.as_str(), file.is_folder, file.size), ("y.bin", false, 40));
    assert_eq!(read(&fs, "/top.txt"), b"abc");
    assert_eq!(read(&fs, "/日本.txt"), b"nihon");
    assert_eq!(read(&fs, "/a/deep/y.bin"), [7; 40]);
    let mut file = fs.open("/a/x.bin").unwrap();
    let mut buffer = [0u8; 16];
    assert_eq!(file.read_at(3, &mut buffer).unwrap(), 2);
    assert_eq!(&buffer[..2], b"lo");
    assert_eq!(file.read_at(5, &mut buffer).unwrap(), 0);
    let kind = |result: io::Result<Entry>| result.unwrap_err().kind();
    for missing in ["/c", "/a/x.bin/z", "/A"] {
        assert_eq!(kind(fs.stat(missing)), io::ErrorKind::NotFound, "{missing}");
    }
    assert_eq!(kind(fs.stat("/a/../top.txt")), io::ErrorKind::InvalidInput);
    assert_eq!(fs.open("/a").err().map(|error| error.kind()), Some(io::ErrorKind::IsADirectory));
    assert_eq!(fs.list("/top.txt", &mut |_| true).unwrap_err().kind(), io::ErrorKind::NotADirectory);
}

#[test]
fn refuses_every_change() {
    let (fs, _) = romfs(sample());
    let refused = |result: io::Result<()>| Failure::carried(&result.unwrap_err());
    assert_eq!(refused(fs.mkdir("/new")), Some(Failure::GameCardReadOnly));
    assert_eq!(refused(fs.remove_file("/top.txt")), Some(Failure::GameCardReadOnly));
    assert_eq!(refused(fs.remove_dir("/a")), Some(Failure::GameCardReadOnly));
    assert_eq!(refused(fs.rename("/top.txt", "/z")), Some(Failure::GameCardReadOnly));
    assert!(fs.create("/n", None).is_err() && fs.append("/top.txt", None).is_err() && fs.space().is_err());
    assert_eq!(read(&fs, "/top.txt"), b"abc");
}

#[test]
fn damaged_trees_fail_instead_of_looping() {
    let mut looped = sample();
    // The first child folder names itself as its next sibling.
    let folders_at = u32_le(&looped, DIR_TABLE_WORD * 4).unwrap() as usize;
    let first = u32_le(&looped, folders_at + 8).unwrap();
    looped[folders_at + first as usize + 4..][..4].copy_from_slice(&first.to_le_bytes());
    let (fs, _) = romfs(looped);
    assert_eq!(fs.stat("/missing").unwrap_err().kind(), io::ErrorKind::InvalidData);
    let mut header = sample();
    header[0] = 0x10;
    assert_eq!(romfs(header).0.stat("/").unwrap_err().kind(), io::ErrorKind::InvalidData);
    let mut huge = sample();
    huge[(FILE_TABLE_WORD + 1) * 4..][..4].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(Failure::carried(&romfs(huge).0.stat("/").unwrap_err()), Some(Failure::CardUnreadable));
    let (cut, _) = romfs(sample()[..0x30].to_vec());
    assert_eq!(cut.stat("/").unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
}
