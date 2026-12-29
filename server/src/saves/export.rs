//! A backup sent as a ZIP, read as it goes.

use std::io::{self, Write};
use std::sync::Arc;

use super::info::INFO_FILE;
use super::layout::{SAVE_FOLDER, info_path};
use super::verify::checked;
use super::{Backup, DEPTH_MAX};
use crate::archive::pack::{self, Zip};
use crate::failure::Failure;
use crate::paths;
use crate::platform::{Fs, Threads};
use crate::pump::{self, Reader};
use crate::state::{State, Transfer};
use crate::storage::saves::Game;
use crate::{time, title_id};

/// Bytes of the game's name a download's name keeps.
const NAME_BYTES_MAX: usize = 100;

/// A file or folder of the archive.
struct Member {
    /// Its name in the archive; a folder's ends `/`.
    name: String,
    /// Where a file is read from; none for a folder.
    source: Option<String>,
    size: u64,
}

/// A backup, checked and listed, ready to send.
pub struct Export {
    members: Vec<Member>,
    stamp: u32,
    /// The archive's bytes.
    pub length: u64,
    /// What a download of it is called.
    pub name: String,
}

impl Export {
    /// Lists `backup` for sending; refuses one that is damaged.
    #[optimize(size)]
    pub fn new(fs: &dyn Fs, game: &Game, backup: &Backup, transfer: Option<&Transfer>) -> io::Result<Export> {
        let root = checked(fs, game, &backup.path, transfer)?;
        let mut members = Vec::new();
        let mut prefix = String::new();
        if root != backup.path {
            let notes = fs.stat(&info_path(&backup.path))?;
            members.push(Member { name: INFO_FILE.into(), source: Some(info_path(&backup.path)), size: notes.size });
            prefix = format!("{SAVE_FOLDER}/");
            members.push(Member { name: prefix.clone(), source: None, size: 0 });
        }
        walk(fs, (&root, ""), &prefix, &mut members, DEPTH_MAX)?;
        let sizes = members.iter().map(|member| (member.name.len(), member.source.as_ref().map(|_| member.size)));
        let length = pack::length(sizes).ok_or_else(|| Failure::TooLarge.io(io::ErrorKind::FileTooLarge))?;
        Ok(Export { members, stamp: time::dos_stamp(backup.made), length, name: file_name(game, backup) })
    }

    /// Writes the archive to `out`, reading each file in turn.
    pub fn send(
        &self,
        fs: &dyn Fs,
        (system, state): (&dyn Threads, &State),
        transfer: &Arc<Transfer>,
        out: &mut dyn Write,
    ) -> io::Result<()> {
        let piece = |bytes: Vec<u8>, out: &mut dyn Write| -> io::Result<()> {
            out.write_all(&bytes)?;
            transfer.add(bytes.len());
            state.sent(transfer.peer(), bytes.len() as u64);
            Ok(())
        };
        let mut zip = Zip::new(self.stamp);
        for member in &self.members {
            pump::stop_if_cancelled(transfer)?;
            let Some(path) = &member.source else {
                piece(zip.folder(&member.name), out)?;
                continue;
            };
            let file = fs.open(path)?;
            piece(zip.begin(&member.name), out)?;
            let mut summed = Summed { out: &mut *out, crc: crc32fast::Hasher::new() };
            pump::download(system, state, transfer, Reader { file, offset: 0, remaining: member.size }, &mut summed)?;
            piece(zip.end(summed.crc.finalize(), member.size), out)?;
        }
        piece(zip.finish(), out)
    }
}

/// Adds what lies in `below`, and under it, to `members`.
fn walk(
    fs: &dyn Fs,
    (root, below): (&str, &str),
    prefix: &str,
    members: &mut Vec<Member>,
    depth: usize,
) -> io::Result<()> {
    let folder = if below.is_empty() { root.to_string() } else { paths::join(root, below) };
    let mut entries = Vec::new();
    fs.list(&folder, &mut |entry| {
        entries.push(entry);
        true
    })?;
    for i in 1..entries.len() {
        let mut at = i;
        while at > 0 && entries[at - 1].name > entries[at].name {
            entries.swap(at - 1, at);
            at -= 1;
        }
    }
    for entry in entries {
        let path = if below.is_empty() { entry.name } else { format!("{below}/{}", entry.name) };
        if entry.is_folder {
            let deeper = depth.checked_sub(1).ok_or_else(|| Failure::BackupDamaged.invalid())?;
            members.push(Member { name: format!("{prefix}{path}/"), source: None, size: 0 });
            walk(fs, (root, &path), prefix, members, deeper)?;
        } else {
            let source = Some(paths::join(root, &path));
            members.push(Member { name: format!("{prefix}{path}"), source, size: entry.size });
        }
    }
    Ok(())
}

/// `<name> <ID> <stamp>.zip`, whole on any file system.
#[optimize(size)]
fn file_name(game: &Game, backup: &Backup) -> String {
    let id = title_id::hex(game.id).to_string();
    let mut name = paths::clean_name(&game.name);
    while name.len() > NAME_BYTES_MAX {
        name.pop();
    }
    let name = name.trim_end_matches(['.', ' ']);
    let named = if name.is_empty() || name == id { String::new() } else { format!("{name} ") };
    format!("{named}{id} {}.zip", backup.name())
}

/// Passes bytes on, summing them.
struct Summed<'a> {
    out: &'a mut dyn Write,
    crc: crc32fast::Hasher,
}

impl Write for Summed<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.out.write_all(bytes)?;
        self.crc.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}
