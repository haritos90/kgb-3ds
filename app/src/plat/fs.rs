//! Archives, folders and files of every storage.

use std::ffi::{CStr, c_void};
use std::io;

use ctru_sys::{
    ARCHIVE_ACTION_COMMIT_SAVE_DATA, ARCHIVE_ACTION_GET_TIMESTAMP, ARCHIVE_NAND_CTR_FS, ARCHIVE_NAND_TWL_FS,
    ARCHIVE_SDMC, ARCHIVE_USER_SAVEDATA, FS_ATTRIBUTE_DIRECTORY, FS_ATTRIBUTE_HIDDEN, FS_Archive, FS_ArchiveResource,
    FS_DirectoryEntry, FS_MediaType, FS_OPEN_CREATE, FS_OPEN_READ, FS_OPEN_WRITE, FS_Path, FS_SystemMediaType,
    FSDIR_Close, FSDIR_Read, FSFILE_Close, FSFILE_Flush, FSFILE_GetSize, FSFILE_Read, FSFILE_SetSize, FSFILE_Write,
    FSUSER_CloseArchive, FSUSER_ControlArchive, FSUSER_CreateDirectory, FSUSER_CreateFile,
    FSUSER_DeleteDirectoryRecursively, FSUSER_DeleteFile, FSUSER_GetArchiveResource, FSUSER_GetSdmcCtrRootPath,
    FSUSER_OpenArchive, FSUSER_OpenDirectory, FSUSER_OpenFile, FSUSER_RenameDirectory, FSUSER_RenameFile, Handle,
    PATH_ASCII, PATH_BINARY, PATH_EMPTY, PATH_UTF16, SYSTEM_MEDIATYPE_CTR_NAND, SYSTEM_MEDIATYPE_SD,
    SYSTEM_MEDIATYPE_TWL_NAND,
};
use server::card;
use server::clock;
use server::failure::Failure;
use server::platform::{Entry, FileRead, FileWrite, Fs, SaveArchive, Space};
use server::storage::{self, Storage};
use server::titles;

use super::result::{check, error};

const DIR_ENTRIES_PER_READ: usize = 32;
/// More than the path of the console's title folder.
const ROOT_PATH_BYTES: usize = 512;

/// What a storage holds, in clusters.
pub fn archive_resource(media: FS_SystemMediaType) -> io::Result<FS_ArchiveResource> {
    let mut resource = FS_ArchiveResource::default();
    // SAFETY: the pointer is to a live local.
    check(unsafe { FSUSER_GetArchiveResource(&raw mut resource, media) })?;
    Ok(resource)
}

/// A storage's free and total bytes.
pub fn archive_space(media: FS_SystemMediaType) -> io::Result<Space> {
    let resource = archive_resource(media)?;
    let cluster = u64::from(resource.clusterSize);
    Ok(Space { free: u64::from(resource.freeClusters) * cluster, total: u64::from(resource.totalClusters) * cluster })
}

/// Writes `buffer` from `*at`, moving `at` once all is written.
pub fn write_all_at(h: Handle, at: &mut u64, buffer: &[u8]) -> io::Result<()> {
    let mut done = 0;
    while done < buffer.len() {
        let rest = &buffer[done..];
        let (from, mut n) = (*at + done as u64, 0u32);
        // SAFETY: an open file, `rest` to write, `n` live.
        check(unsafe { FSFILE_Write(h, &raw mut n, from, rest.as_ptr().cast::<c_void>(), rest.len() as u32, 0) })?;
        if n == 0 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        done += n as usize;
    }
    *at += buffer.len() as u64;
    Ok(())
}

pub struct Wide(Vec<u16>);

impl Wide {
    pub fn new(path: &str) -> Wide {
        Wide(path.encode_utf16().chain(std::iter::once(0)).collect())
    }

    pub fn path(&self) -> FS_Path {
        FS_Path {
            type_: PATH_UTF16,
            size: size_of_val(self.0.as_slice()) as u32,
            data: self.0.as_ptr().cast::<c_void>(),
        }
    }
}

pub fn empty_path() -> FS_Path {
    let empty = c"";
    FS_Path { type_: PATH_EMPTY, size: empty.to_bytes_with_nul().len() as u32, data: empty.as_ptr().cast::<c_void>() }
}

pub fn ascii_path(path: &CStr) -> FS_Path {
    FS_Path { type_: PATH_ASCII, size: path.to_bytes_with_nul().len() as u32, data: path.as_ptr().cast::<c_void>() }
}

pub fn binary_path(words: &[u32]) -> FS_Path {
    FS_Path { type_: PATH_BINARY, size: size_of_val(words) as u32, data: words.as_ptr().cast::<c_void>() }
}

/// What an archive holds, which sets the paths it takes.
#[derive(Clone, Copy)]
enum Holds {
    Storage(Storage),
    /// A title's save data, by plain paths.
    Save,
}

/// One archive; paths of any other are refused.
pub struct Archive {
    arch: FS_Archive,
    holds: Holds,
}

/// The SD card's archive.
pub type Sd = Archive;

impl Archive {
    /// The SD card.
    pub fn open() -> io::Result<Archive> {
        Archive::open_on(Storage::Sd)
    }

    pub fn open_on(storage: Storage) -> io::Result<Archive> {
        let id = match storage {
            Storage::Sd => ARCHIVE_SDMC,
            Storage::CtrNand => ARCHIVE_NAND_CTR_FS,
            Storage::TwlNand => ARCHIVE_NAND_TWL_FS,
            // Their parts open by title; see `open_save`.
            Storage::GameCard | Storage::Saves => return Err(io::ErrorKind::Unsupported.into()),
        };
        let mut arch: FS_Archive = 0;
        // SAFETY: a live handle slot and a static empty path.
        check(unsafe { FSUSER_OpenArchive(&raw mut arch, id, empty_path()) })?;
        Ok(Archive { arch, holds: Holds::Storage(storage) })
    }

    /// A title's save data archive.
    pub fn open_save(title: u64, media: FS_MediaType) -> io::Result<Archive> {
        let path = [u32::from(media), title as u32, (title >> 32) as u32];
        let mut arch: FS_Archive = 0;
        // SAFETY: a live handle slot; `path` outlives the call.
        check(unsafe { FSUSER_OpenArchive(&raw mut arch, ARCHIVE_USER_SAVEDATA, binary_path(&path)) })?;
        Ok(Archive { arch, holds: Holds::Save })
    }

    /// Its system storage; parts opened by title have none.
    fn media(&self) -> io::Result<FS_SystemMediaType> {
        match self.holds {
            Holds::Storage(Storage::Sd) => Ok(SYSTEM_MEDIATYPE_SD),
            Holds::Storage(Storage::CtrNand) => Ok(SYSTEM_MEDIATYPE_CTR_NAND),
            Holds::Storage(Storage::TwlNand) => Ok(SYSTEM_MEDIATYPE_TWL_NAND),
            Holds::Storage(Storage::GameCard | Storage::Saves) | Holds::Save => Err(io::ErrorKind::Unsupported.into()),
        }
    }

    /// `path` as this archive takes it.
    fn within<'a>(&self, path: &'a str) -> io::Result<&'a str> {
        match self.holds {
            Holds::Storage(storage) => storage::within(storage, path),
            Holds::Save => storage::plain(path),
        }
    }

    fn open_file(&self, path: &str, flags: u32) -> io::Result<Handle> {
        let w = Wide::new(path);
        let mut h: Handle = 0;
        // SAFETY: a live handle slot; `w` outlives the call.
        check(unsafe { FSUSER_OpenFile(&raw mut h, self.arch, w.path(), flags, 0) })?;
        Ok(h)
    }

    /// A new file in a save, made at its size.
    fn create_sized(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let size = size.ok_or_else(|| Failure::InvalidSize.io(io::ErrorKind::InvalidInput))?;
        let w = Wide::new(self.within(path)?);
        // SAFETY: the open archive; `w` outlives the call.
        check(unsafe { FSUSER_CreateFile(self.arch, w.path(), 0, size) })?;
        Ok(Writer::fixed(self.open_file(self.within(path)?, u32::from(FS_OPEN_WRITE))?))
    }

    /// The modification time in one card call.
    fn timestamp(&self, path: &str) -> Option<u64> {
        let w = Wide::new(path);
        let wide_path = w.path();
        let mut milliseconds: u64 = 0;
        // SAFETY: the open archive; `wide_path` and `milliseconds` outlive the call.
        let code = unsafe {
            FSUSER_ControlArchive(
                self.arch,
                ARCHIVE_ACTION_GET_TIMESTAMP,
                wide_path.data.cast_mut(),
                wide_path.size,
                (&raw mut milliseconds).cast::<c_void>(),
                size_of::<u64>() as u32,
            )
        };
        (code >= 0).then(|| clock::unix_seconds(milliseconds as i64))
    }
}

impl SaveArchive for Archive {
    fn commit(&self) -> io::Result<()> {
        let null = std::ptr::null_mut::<c_void>();
        // SAFETY: the open archive; this action takes no buffers.
        check(unsafe { FSUSER_ControlArchive(self.arch, ARCHIVE_ACTION_COMMIT_SAVE_DATA, null, 0, null, 0) })
    }
}

impl Drop for Archive {
    fn drop(&mut self) {
        // SAFETY: closes the archive `open_on` opened, once.
        let _ = unsafe { FSUSER_CloseArchive(self.arch) };
    }
}

fn close_file(h: Handle) {
    // SAFETY: closes an open file, once.
    let _ = unsafe { FSFILE_Close(h) };
}

fn close_dir(handle: Handle) {
    // SAFETY: closes an open folder, once.
    let _ = unsafe { FSDIR_Close(handle) };
}

struct Reader {
    h: Handle,
    size: u64,
}

impl FileRead for Reader {
    fn size(&self) -> u64 {
        self.size
    }

    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let mut n: u32 = 0;
        // SAFETY: an open file, `n` live, `buf.len()` bytes of room.
        check(unsafe {
            FSFILE_Read(self.h, &raw mut n, offset, buffer.as_mut_ptr().cast::<c_void>(), buffer.len() as u32)
        })?;
        Ok(n as usize)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        close_file(self.h);
    }
}

struct Writer {
    h: Handle,
    at: u64,
    end: Option<u64>,
}

impl Writer {
    /// A save's file, made at its size; it never grows.
    fn fixed(h: Handle) -> Box<dyn FileWrite> {
        Box::new(Writer { h, at: 0, end: None })
    }

    /// Preallocates once; growing per write is slow.
    fn open(h: Handle, at: u64, end: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let size = end.map_or(at, |known_end| known_end.max(at));
        if let Err(error) = set_size(h, size) {
            close_file(h);
            return Err(error);
        }
        Ok(Box::new(Writer { h, at, end }))
    }
}

impl FileWrite for Writer {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        write_all_at(self.h, &mut self.at, buffer)
    }

    fn sync(&mut self) -> io::Result<()> {
        // SAFETY: an open file.
        check(unsafe { FSFILE_Flush(self.h) })
    }

    fn finish(mut self: Box<Self>) -> io::Result<()> {
        self.sync()
    }
}

/// Sets an open file's size, growing or cutting it.
fn set_size(h: Handle, size: u64) -> io::Result<()> {
    // SAFETY: an open file and a plain size.
    check(unsafe { FSFILE_SetSize(h, size) })
}

impl Drop for Writer {
    fn drop(&mut self) {
        if self.end.is_some_and(|end| end != self.at) {
            let _ = set_size(self.h, self.at);
        }
        close_file(self.h);
    }
}

fn file_size(h: Handle) -> io::Result<u64> {
    let mut size: u64 = 0;
    // SAFETY: an open file and a live local.
    check(unsafe { FSFILE_GetSize(h, &raw mut size) })?;
    Ok(size)
}

/// An open file as a reader; closed on failure.
pub(super) fn reader(h: Handle) -> io::Result<Box<dyn FileRead>> {
    match file_size(h) {
        Ok(size) => Ok(Box::new(Reader { h, size })),
        Err(error) => {
            close_file(h);
            Err(error)
        }
    }
}

impl Fs for Archive {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        let name = server::paths::name(path).to_string();
        let path = self.within(path)?;
        if path == "/" {
            return Ok(Entry { name, is_folder: true, size: 0, mtime: None, is_hidden: false });
        }
        let as_file = match self.open_file(path, u32::from(FS_OPEN_READ)) {
            Ok(h) => {
                let size = file_size(h);
                close_file(h);
                return Ok(Entry {
                    name,
                    is_folder: false,
                    size: size?,
                    mtime: self.timestamp(path),
                    is_hidden: false,
                });
            }
            Err(error) => error,
        };
        let w = Wide::new(path);
        let mut handle: Handle = 0;
        // SAFETY: a live handle slot; `w` outlives the call.
        check(unsafe { FSUSER_OpenDirectory(&raw mut handle, self.arch, w.path()) })
            .map_err(|as_folder| card::opens_as_neither(as_file, as_folder))?;
        close_dir(handle);
        Ok(Entry { name, is_folder: true, size: 0, mtime: self.timestamp(path), is_hidden: false })
    }

    fn mtime(&self, path: &str) -> Option<u64> {
        self.timestamp(self.within(path).ok()?)
    }

    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        let w = Wide::new(self.within(path)?);
        let mut handle: Handle = 0;
        // SAFETY: a live handle slot; `w` outlives the call.
        check(unsafe { FSUSER_OpenDirectory(&raw mut handle, self.arch, w.path()) })?;
        let mut entries: Vec<FS_DirectoryEntry> = vec![FS_DirectoryEntry::default(); DIR_ENTRIES_PER_READ];
        let result = loop {
            let mut n: u32 = 0;
            // SAFETY: an open folder; `entries` holds `entries.len()` slots.
            let code = unsafe { FSDIR_Read(handle, &raw mut n, entries.len() as u32, entries.as_mut_ptr()) };
            if code < 0 {
                break Err(error(code));
            }
            if n == 0 {
                break Ok(());
            }
            let mut go = true;
            for listed in &entries[..n as usize] {
                let length = listed.name.iter().position(|&unit| unit == 0).unwrap_or(listed.name.len());
                let entry = Entry {
                    name: String::from_utf16_lossy(&listed.name[..length]),
                    is_folder: listed.attributes & FS_ATTRIBUTE_DIRECTORY != 0,
                    size: listed.fileSize,
                    mtime: None,
                    is_hidden: listed.attributes & FS_ATTRIBUTE_HIDDEN != 0,
                };
                if !each(entry) {
                    go = false;
                    break;
                }
            }
            if !go {
                break Ok(());
            }
        };
        close_dir(handle);
        result
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        reader(self.open_file(self.within(path)?, u32::from(FS_OPEN_READ))?)
    }

    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        if let Holds::Save = self.holds {
            return self.create_sized(path, size);
        }
        let h = self.open_file(self.within(path)?, u32::from(FS_OPEN_WRITE | FS_OPEN_CREATE))?;
        if let Err(error) = set_size(h, 0) {
            close_file(h);
            return Err(error);
        }
        Writer::open(h, 0, size)
    }

    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        let h = self.open_file(self.within(path)?, u32::from(FS_OPEN_WRITE))?;
        match file_size(h) {
            Ok(at) => Writer::open(h, at, size),
            Err(error) => {
                close_file(h);
                Err(error)
            }
        }
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        let w = Wide::new(self.within(path)?);
        // SAFETY: the open archive; `w` outlives the call.
        check(unsafe { FSUSER_CreateDirectory(self.arch, w.path(), 0) })
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        let w = Wide::new(self.within(path)?);
        // SAFETY: the open archive; `w` outlives the call.
        check(unsafe { FSUSER_DeleteFile(self.arch, w.path()) })
    }

    fn shrink(&self, path: &str, size: u64) -> io::Result<()> {
        let h = self.open_file(self.within(path)?, u32::from(FS_OPEN_WRITE))?;
        let shrunk = set_size(h, size);
        close_file(h);
        shrunk
    }

    fn remove_dir(&self, path: &str) -> io::Result<()> {
        let w = Wide::new(self.within(path)?);
        // SAFETY: the open archive; `w` outlives the call.
        check(unsafe { FSUSER_DeleteDirectoryRecursively(self.arch, w.path()) })
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let dir = self.stat(from)?.is_folder;
        if self.stat(to).is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        let (wide_from, wide_to) = (Wide::new(self.within(from)?), Wide::new(self.within(to)?));
        check(if dir {
            // SAFETY: the open archive; `wide_from` and `wide_to` outlive the call.
            unsafe { FSUSER_RenameDirectory(self.arch, wide_from.path(), self.arch, wide_to.path()) }
        } else {
            // SAFETY: the open archive; `wide_from` and `wide_to` outlive the call.
            unsafe { FSUSER_RenameFile(self.arch, wide_from.path(), self.arch, wide_to.path()) }
        })
    }

    fn space(&self) -> io::Result<Space> {
        archive_space(self.media()?)
    }

    fn cluster(&self) -> Option<u64> {
        let resource = archive_resource(self.media().ok()?).ok()?;
        Some(u64::from(resource.clusterSize))
    }

    fn titles_root(&self) -> Option<String> {
        self.media().ok().filter(|media| *media == SYSTEM_MEDIATYPE_SD)?;
        let mut told = [0u8; ROOT_PATH_BYTES];
        // SAFETY: `told` holds `told.len()` bytes.
        check(unsafe { FSUSER_GetSdmcCtrRootPath(told.as_mut_ptr(), told.len() as u32) }).ok()?;
        titles::root_in(&told)
    }
}
