//! A backup's content hash, made as its files are copied.

use std::fmt;
use std::io;
use std::sync::{Arc, Mutex};

use sha2::{Digest, Sha256};

use crate::bytes::hex;
use crate::failure::Failure;
use crate::homebrew::update::digest_of;
use crate::lock::LockExt;
use crate::paths;
use crate::platform::{Entry, FileRead, FileWrite, Fs, Space};
use crate::pump;
use crate::state::Transfer;

const PREFIX: &str = "sha256:";
/// Hex digits of a SHA-256.
const DIGITS: usize = 64;

/// A SHA-256, written `sha256:` and its hex digits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hash(String);

impl Hash {
    pub fn of(digest: &[u8]) -> Hash {
        Hash(format!("{PREFIX}{}", hex(digest).to_ascii_lowercase()))
    }

    pub fn parse(text: &str) -> Option<Hash> {
        let digits = text.strip_prefix(PREFIX)?;
        let is_hex = digits.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
        (digits.len() == DIGITS && is_hex).then(|| Hash(text.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Hash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A file or folder of a backup, as hashed.
struct Seen {
    /// Below the backup's save folder, without a leading slash.
    path: String,
    size: u64,
    /// None for a folder.
    digest: Option<Vec<u8>>,
}

type Shared = Arc<Mutex<Vec<Seen>>>;

/// The hash over `seen`: each path, size and file digest.
#[optimize(size)]
fn combine(mut seen: Vec<Seen>) -> Hash {
    for i in 1..seen.len() {
        let mut at = i;
        while at > 0 && seen[at - 1].path > seen[at].path {
            seen.swap(at - 1, at);
            at -= 1;
        }
    }
    let mut sha = Sha256::new();
    for each in &seen {
        sha.update([u8::from(each.digest.is_some())]);
        sha.update((each.path.len() as u32).to_le_bytes());
        sha.update(each.path.as_bytes());
        sha.update(each.size.to_le_bytes());
        sha.update(each.digest.as_deref().unwrap_or_default());
    }
    Hash::of(&sha.finalize())
}

/// Folder levels a backup's files may lie under.
const DEPTH_MAX: usize = 16;

/// The content hash of the files below `root`, read back.
pub(super) fn tree_hash(fs: &dyn Fs, root: &str, transfer: Option<&Transfer>) -> io::Result<Hash> {
    let mut seen = Vec::new();
    walk(fs, (root, ""), transfer, &mut seen, DEPTH_MAX)?;
    Ok(combine(seen))
}

/// Adds what lies in `below`, and under it, to `seen`.
fn walk(
    fs: &dyn Fs,
    (root, below): (&str, &str),
    transfer: Option<&Transfer>,
    seen: &mut Vec<Seen>,
    depth: usize,
) -> io::Result<()> {
    let folder = if below.is_empty() { root.to_string() } else { paths::join(root, below) };
    let mut entries = Vec::new();
    fs.list(&folder, &mut |entry| {
        entries.push(entry);
        true
    })?;
    for entry in entries {
        transfer.map_or(Ok(()), pump::stop_if_cancelled)?;
        let path = if below.is_empty() { entry.name } else { format!("{below}/{}", entry.name) };
        if entry.is_folder {
            let deeper = depth.checked_sub(1).ok_or_else(|| Failure::BackupDamaged.invalid())?;
            seen.push(Seen { path: path.clone(), size: 0, digest: None });
            walk(fs, (root, &path), transfer, seen, deeper)?;
        } else {
            let digest = digest_of(fs, &paths::join(root, &path))?;
            seen.push(Seen { path, size: entry.size, digest: Some(digest) });
        }
    }
    Ok(())
}

/// A card that hashes what is made below `base`.
pub(super) struct Tallied<'a> {
    inner: &'a dyn Fs,
    base: String,
    seen: Shared,
}

impl<'a> Tallied<'a> {
    pub fn new(inner: &'a dyn Fs, base: &str) -> Tallied<'a> {
        Tallied { inner, base: base.to_string(), seen: Shared::default() }
    }

    /// The hash of everything made, once the copy is whole.
    pub fn finish(self) -> Hash {
        combine(std::mem::take(&mut *self.seen.locked()))
    }

    fn below(&self, path: &str) -> Option<String> {
        path.strip_prefix(&self.base)?.strip_prefix('/').map(str::to_string)
    }
}

/// A file written through, its bytes hashed as they pass.
struct Hashing {
    out: Box<dyn FileWrite>,
    sha: Sha256,
    size: u64,
    path: String,
    seen: Shared,
}

impl FileWrite for Hashing {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        self.out.write(buffer)?;
        self.sha.update(buffer);
        self.size += buffer.len() as u64;
        Ok(())
    }

    fn finish(self: Box<Self>) -> io::Result<()> {
        let Hashing { out, sha, size, path, seen } = *self;
        out.finish()?;
        seen.locked().push(Seen { path, size, digest: Some(sha.finalize().to_vec()) });
        Ok(())
    }
}

impl Fs for Tallied<'_> {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        self.inner.list(path, each)
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        self.inner.open(path)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let out = self.inner.create(path, size)?;
        Ok(match self.below(path) {
            Some(path) => Box::new(Hashing { out, sha: Sha256::new(), size: 0, path, seen: self.seen.clone() }),
            None => out,
        })
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)?;
        if let Some(path) = self.below(path) {
            self.seen.locked().push(Seen { path, size: 0, digest: None });
        }
        Ok(())
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }

    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}
