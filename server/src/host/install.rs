//! In-memory CIA/ticket install sink modeling overwrite and replace.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::Shelf;
use crate::cia;
use crate::failure::Failure;
use crate::lock::LockExt;
use crate::platform::{INSTALL_BLOCK, InstallMode, InstallSink, Media, RawTicket, Title};
use crate::title_id;

/// DSiWare's TWL NAND title folder: DSi platform plus unflagged category.
const DSI_PLATFORM: u32 = 0x0003_0000;
const CATEGORY_UNFLAGGED: u32 = 0x7FFF;
/// Size of a DSiWare `banner.sav` file on TWL NAND.
const BANNER_SAV_BYTES: usize = 0x23C0;

pub(super) struct HostInstall {
    pub titles: Arc<Mutex<Vec<Title>>>,
    pub title: Title,
    pub mode: InstallMode,
    pub installed_version: Option<u16>,
    pub delay: Duration,
    pub image: Arc<Mutex<Vec<u8>>>,
    pub shelf: Arc<Mutex<Option<Shelf>>>,
    pub tickets: Arc<Mutex<Vec<Vec<u8>>>>,
    pub twl_nand: Option<PathBuf>,
    /// A short write must be the last.
    pub is_short: bool,
    pub is_misaligned: bool,
}

impl InstallSink for HostInstall {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        std::thread::sleep(self.delay.mul_f64(buffer.len() as f64 / 1_048_576.0));
        let mut image = self.image.locked();
        if let Some(shelf) = self.shelf.locked().as_ref() {
            shelf.put(image.len() as u64, buffer.len() as u64)?;
        }
        self.is_misaligned |= self.is_short;
        self.is_short = buffer.len() != INSTALL_BLOCK;
        image.extend_from_slice(buffer);
        drop(image);
        self.title.size += buffer.len() as u64;
        Ok(())
    }

    /// Refuses misaligned blocks and lower-version overwrites.
    fn finish(self: Box<Self>) -> io::Result<()> {
        if self.is_misaligned {
            return Err(Failure::InvalidSize.io(io::ErrorKind::InvalidInput));
        }
        let image = self.image.locked();
        let version = cia::cia_version(&image).unwrap_or_default();
        let overwrites = self.mode == InstallMode::Overwrite;
        if overwrites && self.installed_version.is_some_and(|old| version < old) {
            return Err(Failure::InvalidData.io(io::ErrorKind::InvalidData));
        }
        hold_ticket(&self.tickets, &image);
        if overwrites {
            let mut titles = self.titles.locked();
            if let Some(existing) =
                titles.iter_mut().find(|installed| installed.id == self.title.id && installed.media == self.title.media)
            {
                existing.version = version;
                existing.size = self.title.size;
            } else {
                titles.push(Title { version, ..self.title });
            }
            return Ok(());
        }
        let id = self.title.id;
        let media = self.title.media;
        self.titles.locked().push(Title { version, ..self.title });
        if media == Some(Media::Nand)
            && title_id::is_dsiware(id)
            && let Some(twl_root) = &self.twl_nand
        {
            seed_dsiware_saves(twl_root, id, &image)?;
        }
        Ok(())
    }

    fn cancel(self: Box<Self>) {
        self.shelf.locked().as_ref().inspect(|shelf| shelf.clear());
    }
}

/// Holds the ticket in `image`, beside its title's others.
fn hold_ticket(tickets: &Mutex<Vec<Vec<u8>>>, image: &[u8]) {
    let within = || {
        let header = cia::Header::parse(image)?;
        let at = usize::try_from(header.ticket_offset()).ok()?;
        image.get(at..at + header.ticket as usize)
    };
    let same = |bytes: &[u8]| RawTicket::parse(bytes).map(|raw| (raw.title, raw.id));
    let Some(ticket) = [Some(image), within()].into_iter().flatten().find(|bytes| same(bytes).is_some()) else {
        return;
    };
    let mut held = tickets.locked();
    held.retain(|bytes| same(bytes) != same(ticket));
    held.push(ticket.to_vec());
}

/// Removes a title's TWL NAND folder, as `AM_DeleteTitle` does.
pub(super) fn remove_twl_title(twl_root: &Path, title: u64) -> io::Result<()> {
    let dir = twl_title_dir(twl_root, title);
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}

/// Creates zeroed save files AM pre-allocates from TMD save sizes.
fn seed_dsiware_saves(twl_root: &Path, title: u64, image: &[u8]) -> io::Result<()> {
    let Some(sizes) = cia::cia_save_sizes(image) else { return Ok(()) };
    if sizes.public == 0 && sizes.private == 0 && !sizes.has_banner {
        return Ok(());
    }
    let data = twl_title_dir(twl_root, title).join("data");
    fs::create_dir_all(&data)?;
    if sizes.public > 0 {
        fs::write(data.join("public.sav"), vec![0u8; sizes.public as usize])?;
    }
    if sizes.private > 0 {
        fs::write(data.join("private.sav"), vec![0u8; sizes.private as usize])?;
    }
    if sizes.has_banner {
        fs::write(data.join("banner.sav"), vec![0u8; BANNER_SAV_BYTES])?;
    }
    Ok(())
}

fn twl_title_dir(twl_root: &Path, title: u64) -> PathBuf {
    let high = DSI_PLATFORM | (title_id::high(title) & CATEGORY_UNFLAGGED);
    twl_root.join("title").join(format!("{high:08x}")).join(format!("{:08x}", title_id::low(title)))
}
