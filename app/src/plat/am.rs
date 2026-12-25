//! The title manager: installs, removals and the title list.

use std::io;
use std::ptr;
use std::sync::Arc;

use ctru_sys::{
    AM_CancelCIAInstall, AM_ContentInfo, AM_DeleteAllPendingTitles, AM_DeletePendingTitle, AM_DeleteTitle,
    AM_FinishCiaInstall, AM_GetNumExistingContentInfos, AM_GetNumPendingTitles, AM_GetPendingTitleList,
    AM_GetTitleCount, AM_GetTitleExtDataId, AM_GetTitleInfo, AM_GetTitleList, AM_GetTitleProductCode,
    AM_ListExistingContentInfos, AM_QueryAvailableExternalTitleDatabase, AM_StartCiaInstall,
    AM_StartCiaInstallOverwrite, AM_TitleEntry, AMAPP_GetDLCContentInfoCount, AMNET_InstallTicketAbort,
    AMNET_InstallTicketBegin, AMNET_InstallTicketFinish, FS_MediaType, Handle, MEDIATYPE_GAME_CARD, MEDIATYPE_NAND,
    MEDIATYPE_SD,
};
use server::catalog;
use server::failure::Failure;
use server::platform::{FileRead, Fs, InstallSink, Items, Media, Named, Package, Title};
use server::storage::Storage;
use server::title_id::Kind;
use server::titles::contents::Content;
use server::titles::kept::Build;
use server::titles::listing::{Details, TitleSource};
use server::titles::tickets;

use super::content::open_romfs;
use super::fs::{Archive, write_all_at};
use super::info::text_until_nul;
use super::result::check;

mod names;

pub use self::names::{Names, banner_file, icon_file, large_icon};

pub(super) fn mediatype(media: Media) -> FS_MediaType {
    match media {
        Media::Sd => MEDIATYPE_SD,
        Media::Nand => MEDIATYPE_NAND,
        Media::GameCard => MEDIATYPE_GAME_CARD,
    }
}

/// The high-half bits every DSi title shares.
const TWL_MASK: u32 = 0xFFFF_8000;
const TWL_HIGH: u32 = 0x0004_8000;
/// Room for a product code such as `CTR-P-ABCE`.
const PRODUCT_CODE_BYTES: usize = 16;

fn is_dsiware(id: u64) -> bool {
    (id >> 32) as u32 & TWL_MASK == TWL_HIGH
}

pub struct Sink {
    h: Option<Handle>,
    package: Package,
    at: u64,
    /// A CIA's title and media until it installs whole.
    unfinished: Option<(u64, Media)>,
}

impl Sink {
    /// Ends an unfinished install and what AM left pending.
    fn abort(&mut self) {
        // Nothing can be done if these fail.
        let _ = (self.end_open(), self.clear_pending());
    }

    fn end_open(&mut self) -> io::Result<()> {
        let Some(h) = self.h.take() else { return Ok(()) };
        match self.package {
            // SAFETY: the open install, ended once.
            Package::Cia => check(unsafe { AM_CancelCIAInstall(h) }),
            // SAFETY: the open install, ended once.
            Package::Ticket => check(unsafe { AMNET_InstallTicketAbort(h) }),
        }
    }

    /// Removes the title a stopped or failed install left pending.
    fn clear_pending(&mut self) -> io::Result<()> {
        let Some((title, media)) = self.unfinished.take() else { return Ok(()) };
        // SAFETY: takes plain numbers.
        check(unsafe { AM_DeletePendingTitle(mediatype(media), title) })
    }
}

impl InstallSink for Sink {
    fn write(&mut self, buffer: &[u8]) -> io::Result<()> {
        let h = self.h.ok_or(io::ErrorKind::BrokenPipe)?;
        write_all_at(h, &mut self.at, buffer)
    }

    fn finish(mut self: Box<Self>) -> io::Result<()> {
        let h = self.h.take().ok_or(io::ErrorKind::BrokenPipe)?;
        let finished = match self.package {
            // SAFETY: the open install, finished once.
            Package::Cia => check(unsafe { AM_FinishCiaInstall(h) }),
            // SAFETY: the open install, finished once.
            Package::Ticket => check(unsafe { AMNET_InstallTicketFinish(h) }),
        };
        if finished.is_ok() {
            self.unfinished = None;
        }
        finished
    }

    fn cancel(mut self: Box<Self>) {
        self.abort();
    }
}

impl Drop for Sink {
    fn drop(&mut self) {
        self.abort();
    }
}

/// Makes the title manager reread the SD title list.
fn refresh_database(media: Media) {
    if media == Media::Sd {
        // SAFETY: libctru skips the answer when given null.
        let _ = unsafe { AM_QueryAvailableExternalTitleDatabase(ptr::null_mut()) };
    }
}

/// How a CIA install starts against an existing title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// Removes the installed title before starting.
    Replace,
    /// Overwrites an SD title in place, keeping its save.
    Overwrite,
    /// Starts without deleting; used for self-updates and tickets.
    Keep,
}

/// Opens a title manager install sink using `start`.
pub fn begin(package: Package, title: u64, media: Media, start: Start) -> io::Result<Box<dyn InstallSink>> {
    let mut h: Handle = 0;
    match package {
        Package::Cia => {
            if start == Start::Replace {
                // SAFETY: takes plain numbers.
                let _ = unsafe { AM_DeleteTitle(mediatype(media), title) };
                refresh_database(media);
            }
            if start == Start::Overwrite {
                // SAFETY: a live handle slot and a plain media type.
                check(unsafe { AM_StartCiaInstallOverwrite(&raw mut h, mediatype(media)) })?;
            } else {
                // SAFETY: a plain media type and a live handle slot.
                check(unsafe { AM_StartCiaInstall(mediatype(media), &raw mut h) })?;
            }
        }
        // SAFETY: a live handle slot.
        Package::Ticket => check(unsafe { AMNET_InstallTicketBegin(&raw mut h) })?,
    }
    let unfinished = (package == Package::Cia).then_some((title, media));
    Ok(Box::new(Sink { h: Some(h), package, at: 0, unfinished }))
}

/// Installs `ticket` whole; the title's other tickets stay.
pub fn install_ticket(ticket: &[u8]) -> io::Result<()> {
    let title = tickets::title_of(ticket).ok_or(io::ErrorKind::InvalidData)?;
    let mut sink = begin(Package::Ticket, title, Media::Nand, Start::Keep)?;
    sink.write(ticket)?;
    sink.finish()
}

/// The title manager's entry for one installed title.
fn info(id: u64, media: Media) -> io::Result<AM_TitleEntry> {
    let mut info = AM_TitleEntry::default();
    let mut ids = [id];
    // SAFETY: one ID in, one entry out, both live.
    check(unsafe { AM_GetTitleInfo(mediatype(media), ids.len() as u32, ids.as_mut_ptr(), &raw mut info) })
        .map_err(|_| io::Error::from(io::ErrorKind::NotFound))?;
    if info.titleID != id {
        return Err(io::ErrorKind::NotFound.into());
    }
    Ok(info)
}

/// The installed version of `id`, without listing every title.
pub fn version(id: u64, media: Media) -> io::Result<u16> {
    info(id, media).map(|entry| entry.version)
}

/// Like `version`; none only when the list lacks `id`.
#[optimize(size)]
pub fn version_if_there(id: u64, media: Media) -> io::Result<Option<u16>> {
    match version(id, media) {
        Err(error) if ids_on(media)?.contains(&id) => Err(error),
        read => Ok(read.ok()),
    }
}

fn build_of(info: &AM_TitleEntry, media: Media) -> Build {
    Build { id: info.titleID, media, version: info.version, size: info.size }
}

/// Removes a title and leaves its ticket.
pub fn delete(id: u64, media: Media) -> io::Result<()> {
    // Game card titles and system titles stay.
    if media != Media::Sd && !is_dsiware(id) {
        return Err(Failure::SystemNotRemoved.io(io::ErrorKind::PermissionDenied));
    }
    info(id, media)?;
    // SAFETY: takes plain numbers.
    check(unsafe { AM_DeleteTitle(mediatype(media), id) })?;
    refresh_database(media);
    Ok(())
}

/// Installs started and left unfinished.
pub fn pending() -> io::Result<u32> {
    let mut n: u32 = 0;
    // SAFETY: the pointer is to a live local.
    check(unsafe { AM_GetNumPendingTitles(&raw mut n, MEDIATYPE_SD) })?;
    Ok(n)
}

/// Titles of unfinished installs on `media`.
pub fn pending_on(media: Media) -> io::Result<Vec<u64>> {
    let media = mediatype(media);
    let mut count: u32 = 0;
    // SAFETY: the pointer is to a live local.
    check(unsafe { AM_GetNumPendingTitles(&raw mut count, media) })?;
    let mut ids = vec![0u64; count as usize];
    let mut read: u32 = 0;
    // SAFETY: `ids` holds `count` entries.
    check(unsafe { AM_GetPendingTitleList(&raw mut read, ids.as_mut_ptr(), count, media) })?;
    ids.truncate(read as usize);
    Ok(ids)
}

/// Titles of unfinished installs, on SD and NAND.
pub fn pending_ids() -> io::Result<Vec<u64>> {
    Ok([pending_on(Media::Sd)?, pending_on(Media::Nand)?].concat())
}

/// Removes every pending title on the SD card.
pub fn clear_pending() -> io::Result<()> {
    // SAFETY: takes a plain media type.
    check(unsafe { AM_DeleteAllPendingTitles(MEDIATYPE_SD) })
}

/// A DLC's items, its first content left out.
fn items(id: u64, media: Media) -> Option<Items> {
    let mut installed: u32 = 0;
    // SAFETY: the pointer is to a live local.
    check(unsafe { AM_GetNumExistingContentInfos(&raw mut installed, id, mediatype(media)) }).ok()?;
    let mut listed: u32 = 0;
    // SAFETY: the pointer is to a live local.
    let total = check(unsafe { AMAPP_GetDLCContentInfoCount(&raw mut listed, mediatype(media), id) }).ok();
    // Unknown when am:app refuses.
    Some(Items { installed: installed.saturating_sub(1), total: total.map(|()| listed.saturating_sub(1)) })
}

/// The title's product code; empty when AM will not tell.
fn product(id: u64, media: Media) -> String {
    let mut code = [0 as libc::c_char; PRODUCT_CODE_BYTES];
    // SAFETY: `code` has the room a product code needs.
    let result = unsafe { AM_GetTitleProductCode(mediatype(media), id, code.as_mut_ptr()) };
    if result >= 0 { text_until_nul(&code) } else { String::new() }
}

/// A 3DS game card's title and product code.
pub fn card_title() -> io::Result<Title> {
    let mut ids = [0u64; 1];
    let mut read: u32 = 0;
    // SAFETY: `ids` has room for one ID; `read` is live.
    check(unsafe { AM_GetTitleList(&raw mut read, MEDIATYPE_GAME_CARD, ids.len() as u32, ids.as_mut_ptr()) })?;
    if read == 0 {
        return Err(io::ErrorKind::NotFound.into());
    }
    let mut info = AM_TitleEntry::default();
    // SAFETY: one ID in, one entry out, both live.
    check(unsafe { AM_GetTitleInfo(MEDIATYPE_GAME_CARD, ids.len() as u32, ids.as_mut_ptr(), &raw mut info) })?;
    let (id, media) = (info.titleID, Media::GameCard);
    let product = product(id, media);
    Ok(Title { id, media: Some(media), version: info.version, size: info.size, product, ..Title::default() })
}

/// A title's installed contents, as its TMD lists them.
fn content_infos(id: u64, media: Media) -> Option<Vec<AM_ContentInfo>> {
    let mut count: u32 = 0;
    // SAFETY: the pointer is to a live local.
    check(unsafe { AM_GetNumExistingContentInfos(&raw mut count, id, mediatype(media)) }).ok()?;
    let mut infos = vec![AM_ContentInfo::default(); count as usize];
    let mut read: u32 = 0;
    let out = infos.as_mut_ptr();
    // SAFETY: `out` holds `count` entries; `read` is live.
    check(unsafe { AM_ListExistingContentInfos(&raw mut read, out, 0, count, id, mediatype(media)) }).ok()?;
    infos.truncate(read as usize);
    Some(infos)
}

/// Each installed content's index and size.
pub fn contents(id: u64, media: Media) -> Option<Vec<Content>> {
    let infos = content_infos(id, media)?;
    Some(infos.iter().map(|info| Content { index: info.index, size: info.size }).collect())
}

/// A title's extra data ID, from its extended header.
pub fn extdata_id(id: u64, media: Media) -> Option<u64> {
    let mut extdata: u64 = 0;
    // SAFETY: the pointer is to a live local.
    check(unsafe { AM_GetTitleExtDataId(&raw mut extdata, mediatype(media), id) }).ok()?;
    Some(extdata).filter(|extdata| *extdata != 0)
}

/// Listed: SD titles, DSiWare and known system apps.
fn is_listed(id: u64, media: Media) -> bool {
    media == Media::Sd || Kind::of(id) == Kind::DsiWare || catalog::is_system_app(id)
}

/// The ID of every title on one media.
#[optimize(size)]
fn ids_on(media: Media) -> io::Result<Vec<u64>> {
    let media_type = mediatype(media);
    let mut count: u32 = 0;
    // SAFETY: the pointer is to a live local.
    check(unsafe { AM_GetTitleCount(media_type, &raw mut count) })?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let mut ids = vec![0u64; count as usize];
    let mut read: u32 = 0;
    // SAFETY: `ids` has room for `count` IDs; `read` is live.
    check(unsafe { AM_GetTitleList(&raw mut read, media_type, count, ids.as_mut_ptr()) })?;
    ids.truncate(read as usize);
    Ok(ids)
}

/// One media's titles, as the list shows them.
fn list_media(media: Media, out: &mut Vec<Build>) -> io::Result<()> {
    let media_type = mediatype(media);
    let mut ids = ids_on(media)?;
    ids.retain(|&id| is_listed(id, media));
    if ids.is_empty() {
        return Ok(());
    }
    let mut infos = vec![AM_TitleEntry::default(); ids.len()];
    // SAFETY: `ids` and `infos` hold `ids.len()` entries each.
    if unsafe { AM_GetTitleInfo(media_type, ids.len() as u32, ids.as_mut_ptr(), infos.as_mut_ptr()) } < 0 {
        infos.iter_mut().zip(&ids).for_each(|(i, id)| i.titleID = *id);
    }
    out.extend(infos.iter().map(|info| build_of(info, media)));
    Ok(())
}

/// The console's titles by stage; the card's are read apart.
impl TitleSource for Names {
    /// SD titles, then NAND's.
    fn builds(&self) -> io::Result<Vec<Build>> {
        let mut out = Vec::new();
        list_media(Media::Sd, &mut out)?;
        if let Err(error) = list_media(Media::Nand, &mut out)
            && out.is_empty()
        {
            return Err(error);
        }
        Ok(out)
    }

    fn build(&self, id: u64, media: Media) -> Option<Build> {
        let info = info(id, media).ok().filter(|_| is_listed(id, media))?;
        Some(build_of(&info, media))
    }

    fn named(&self, build: &Build) -> io::Result<Named> {
        Names::named(self, build.id, build.media)
    }

    fn details(&self, build: &Build) -> Details {
        let items = (Kind::of(build.id) == Kind::Dlc).then(|| items(build.id, build.media)).flatten();
        Details { product: product(build.id, build.media), items }
    }

    fn romfs(&self, build: &Build) -> io::Result<Box<dyn FileRead>> {
        open_romfs(build.id, mediatype(build.media))
    }

    fn region(&self) -> Option<u8> {
        Names::region(self)
    }

    /// Only read, for HOME Menu's icons, whatever NAND access is.
    fn ctr_nand(&self) -> io::Result<Arc<dyn Fs>> {
        Ok(Arc::new(Archive::open_on(Storage::CtrNand)?))
    }

    /// A handle of the scan's own, whatever NAND access is.
    fn twl_nand(&self) -> io::Result<Arc<dyn Fs>> {
        Ok(Arc::new(Archive::open_on(Storage::TwlNand)?))
    }
}
