//! A folder on the computer as one console storage.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::ffi;
use super::names::{CardNames, Folding};
use crate::failure::Failure;
use crate::platform::{Entry, FileRead, FileWrite, Fs, SaveArchive, Space};
use crate::storage::{self, Storage};

pub struct HostFs {
    root: PathBuf,
    space: Option<Space>,
    /// The storage it stands in for; other paths are refused.
    storage: Storage,
    /// Names held as the card holds them, when set.
    names: Option<CardNames>,
    /// The console's own title folder, when it tells one.
    titles_root: Option<String>,
}
impl HostFs {
    pub fn new(root: impl AsRef<Path>) -> io::Result<Self> {
        fs::create_dir_all(&root)?;
        Ok(Self {
            root: root.as_ref().canonicalize()?,
            space: None,
            storage: Storage::Sd,
            names: None,
            titles_root: None,
        })
    }
    fn card_names(&mut self) -> &mut CardNames {
        let root = &self.root;
        self.names.get_or_insert_with(|| CardNames::seed(root))
    }
    /// Takes and refuses names as the card does.
    pub fn with_card_names(mut self) -> Self {
        self.card_names();
        self
    }
    /// Sets how the stand-in card folds file names.
    pub fn with_folding(mut self, folding: Folding) -> Self {
        self.card_names().set_folding(folding);
        self
    }
    /// Refuses, as the card would, paths over `units` long.
    pub fn with_path_units(mut self, units: usize) -> Self {
        self.card_names().path_units = Some(units);
        self
    }
    /// Removes the stand-in card's whole-path unit ceiling.
    pub fn without_path_limit(mut self) -> Self {
        self.card_names().path_units = None;
        self
    }
    /// Toggles FAT 8.3 short aliases on the stand-in card.
    pub fn with_short_names(mut self, enabled: bool) -> Self {
        self.card_names().set_short_names(enabled);
        self
    }
    /// Sets the error kind returned for over-long paths.
    pub fn with_long_error(mut self, kind: io::ErrorKind) -> Self {
        self.card_names().long_error = kind;
        self
    }
    pub fn with_space(mut self, space: Space) -> Self {
        self.space = Some(space);
        self
    }
    /// Tells `root` as the console's own title folder.
    pub fn with_titles_root(mut self, root: String) -> Self {
        self.titles_root = Some(root);
        self
    }
    /// Stands in for `storage` instead of the SD card.
    pub fn on(mut self, storage: Storage) -> Self {
        self.storage = storage;
        self
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    fn path(&self, path: &str) -> io::Result<PathBuf> {
        let mut out = self.root.clone();
        let within = storage::within(self.storage, path)?;
        for part in Path::new(within).components() {
            match part {
                Component::RootDir | Component::CurDir => continue,
                Component::Normal(name) => out.push(name),
                _ => return Err(Failure::InvalidPath.io(io::ErrorKind::InvalidInput)),
            }
            // The card finds a name in any case.
            if !out.exists()
                && let Some(found) = in_any_case(&out)
            {
                out.set_file_name(found);
            }
            match fs::symlink_metadata(&out) {
                Ok(metadata) if metadata.file_type().is_symlink() => {
                    return Err(Failure::AccessDenied.io(io::ErrorKind::PermissionDenied));
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(out)
    }
}

/// The name beside `path` that differs only by case.
fn in_any_case(path: &Path) -> Option<OsString> {
    let wanted = path.file_name()?.to_str()?;
    let names = fs::read_dir(path.parent()?).ok()?.filter_map(|entry| Some(entry.ok()?.file_name()));
    names.into_iter().find(|name| name.to_str().is_some_and(|name| crate::paths::is_same(name, wanted)))
}
fn entry(path: &Path, name: String) -> io::Result<Entry> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() {
        return Err(Failure::AccessDenied.io(io::ErrorKind::PermissionDenied));
    }
    Ok(Entry {
        name,
        is_folder: metadata.is_dir(),
        size: if metadata.is_dir() { 0 } else { metadata.len() },
        mtime: metadata
            .modified()
            .ok()
            .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
            .map(|elapsed| elapsed.as_secs()),
        is_hidden: false,
    })
}
struct HostRead {
    file: File,
    size: u64,
}
impl FileRead for HostRead {
    fn size(&self) -> u64 {
        self.size
    }
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read(buffer)
    }
}
struct HostWrite {
    file: File,
    at: u64,
    end: Option<u64>,
}
impl HostWrite {
    fn new(mut file: File, at: u64, end: Option<u64>) -> io::Result<HostWrite> {
        file.seek(SeekFrom::Start(at))?;
        if let Some(end) = end {
            file.set_len(end.max(at))?;
        }
        Ok(HostWrite { file, at, end })
    }
}
impl FileWrite for HostWrite {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        if let Err(error) = self.file.write_all(buffer) {
            self.file.seek(SeekFrom::Start(self.at))?;
            return Err(error);
        }
        self.at += buffer.len() as u64;
        Ok(())
    }
    fn sync(&mut self) -> io::Result<()> {
        self.file.sync_data()
    }
    fn finish(self: Box<Self>) -> io::Result<()> {
        self.file.sync_all()
    }
}
impl Drop for HostWrite {
    fn drop(&mut self) {
        if self.end.is_some_and(|end| end != self.at) {
            let _ = self.file.set_len(self.at);
        }
    }
}
impl Fs for HostFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        let name = crate::paths::name(path).into();
        if let Some(names) = &self.names {
            let within = storage::within(self.storage, path)?;
            return names.with_existing(&self.root, within, |at| entry(at, name));
        }
        entry(&self.path(path)?, name)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        if let Some(names) = &self.names {
            let within = storage::within(self.storage, path)?;
            let (folder, mut spellings) = names.list(&self.root, within)?;
            for listed in fs::read_dir(folder)? {
                let found = listed?;
                if found.file_type()?.is_symlink() {
                    continue;
                }
                let host = found.file_name().to_string_lossy().into_owned();
                let Some(spelling) = spellings.remove(&host) else {
                    continue;
                };
                if !each(entry(&found.path(), spelling)?) {
                    break;
                }
            }
            return Ok(());
        }
        for listed in fs::read_dir(self.path(path)?)? {
            let found = listed?;
            if found.file_type()?.is_symlink() {
                continue;
            }
            let name = found.file_name().to_string_lossy().into_owned();
            if !each(entry(&found.path(), name)?) {
                break;
            }
        }
        Ok(())
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        let file = if let Some(names) = &self.names {
            let within = storage::within(self.storage, path)?;
            names.with_existing(&self.root, within, |at| File::open(at))?
        } else {
            File::open(self.path(path)?)?
        };
        let size = file.metadata()?.len();
        Ok(Box::new(HostRead { file, size }))
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let file = if let Some(names) = &self.names {
            let within = storage::within(self.storage, path)?;
            names.create_file(&self.root, within, |at| File::create(at))?
        } else {
            File::create(self.path(path)?)?
        };
        Ok(Box::new(HostWrite::new(file, 0, size)?))
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let open_append = |at: &Path| OpenOptions::new().create(true).write(true).truncate(false).open(at);
        let file = if let Some(names) = &self.names {
            let within = storage::within(self.storage, path)?;
            names.create_file(&self.root, within, open_append)?
        } else {
            open_append(&self.path(path)?)?
        };
        let at = file.metadata()?.len();
        Ok(Box::new(HostWrite::new(file, at, size)?))
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        if let Some(names) = &self.names {
            let within = storage::within(self.storage, path)?;
            return names.mkdir(&self.root, within);
        }
        fs::create_dir(self.path(path)?)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        if let Some(names) = &self.names {
            let within = storage::within(self.storage, path)?;
            return names.remove_file(&self.root, within);
        }
        fs::remove_file(self.path(path)?)
    }
    fn shrink(&self, path: &str, size: u64) -> io::Result<()> {
        let shrink_at = |at: &Path| OpenOptions::new().write(true).open(at)?.set_len(size);
        if let Some(names) = &self.names {
            let within = storage::within(self.storage, path)?;
            return names.with_existing(&self.root, within, shrink_at);
        }
        shrink_at(&self.path(path)?)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        if let Some(names) = &self.names {
            let within = storage::within(self.storage, path)?;
            return names.remove_dir(&self.root, within);
        }
        fs::remove_dir_all(self.path(path)?)
    }
    fn rename(&self, from: &str, to_path: &str) -> io::Result<()> {
        if let Some(names) = &self.names {
            let from_within = storage::within(self.storage, from)?;
            let to_within = storage::within(self.storage, to_path)?;
            return names.rename(&self.root, from_within, to_within);
        }
        let to = self.path(to_path)?;
        if to.try_exists()? {
            return Err(Failure::DestinationExists.io(io::ErrorKind::AlreadyExists));
        }
        fs::rename(self.path(from)?, to)?;
        Ok(())
    }
    fn space(&self) -> io::Result<Space> {
        if let Some(space) = self.space {
            return Ok(space);
        }
        ffi::space(&self.root)
    }
    fn cluster(&self) -> Option<u64> {
        ffi::cluster(&self.root).ok()
    }
    fn titles_root(&self) -> Option<String> {
        self.titles_root.clone()
    }
}

/// A folder as one game's save; writes last at once.
impl SaveArchive for HostFs {
    fn commit(&self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reports_disk_space_and_rejects_escape_paths() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/host-unit");
        let fs = HostFs::new(&root).unwrap();
        let space = fs.space().unwrap();
        assert!(space.total > 0 && space.free <= space.total);
        assert!(fs.cluster().is_some_and(|bytes| bytes > 0 && bytes <= space.total));
        assert!(fs.stat("/../outside").is_err());
        let link = root.join("escape");
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink("/", &link).unwrap();
        assert_eq!(fs.stat("/escape").unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        fs::remove_file(link).unwrap();
    }

    #[test]
    fn card_names_take_255_units_on_any_host_and_refuse_more() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/host-names");
        let _ = fs::remove_dir_all(&root);
        let fs = HostFs::new(&root).unwrap().with_card_names().with_folding(Folding::Unicode).with_path_units(300);
        let (upper, lower) = (format!("/{}", "Ж".repeat(255)), format!("/{}", "ж".repeat(255)));
        fs.create(&upper, None).unwrap().finish().unwrap();
        crate::card::respell(&fs, &upper, &lower, |_| {}).unwrap();
        let mut names = Vec::new();
        fs.list("/", &mut |entry| {
            names.push(entry.name);
            true
        })
        .unwrap();
        assert_eq!((names, fs.stat(&upper).unwrap().name), (vec![lower[1..].to_string()], upper[1..].to_string()));
        let refused = [format!("/{}", "ж".repeat(256)), format!("/{}/{}", "a".repeat(200), "b".repeat(100))];
        for path in refused {
            assert_eq!(fs.stat(&path).unwrap_err().kind(), io::ErrorKind::InvalidFilename, "{path}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
