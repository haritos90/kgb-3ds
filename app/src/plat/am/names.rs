//! Names and icons of installed titles, read from their files.

use std::ffi::c_void;
use std::io;

use ctru_sys::{
    ARCHIVE_SAVEDATA_AND_CONTENT, CFG_LANGUAGE_EN, CFG_LANGUAGE_TW, CFGU_GetSystemLanguage, CFGU_SecureInfoGetRegion,
    FS_OPEN_READ, FSFILE_Close, FSFILE_Read, FSUSER_GetLegacyBannerData, FSUSER_OpenFileDirectly, Handle,
};
use server::banner;
use server::platform::{Media, Named};
use server::smdh;
use server::title_id::Kind;
use ui::model::Icon;

use super::mediatype;
use crate::plat::fs::binary_path;
use crate::plat::info::config_byte;
use crate::plat::result::error;
use crate::platform::Meta;

/// A DS banner's icon drawn small and large.
const SMALL_SIDE: usize = 24;
const LARGE_SIDE: usize = 48;
/// The icon file in a title's ExeFS.
const ICON_PATH: [u32; 5] = [0, 0, 2, u32::from_le_bytes(*b"icon"), 0];

/// Which icons a reading decodes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Icons {
    /// The list's 24 pixel one.
    Small,
    Both,
}

/// Reads titles' icon files in the console's language.
pub struct Names {
    language: usize,
    region: Option<u8>,
}

impl Names {
    pub fn new() -> Names {
        let language = config_byte(CFGU_GetSystemLanguage).filter(|language| *language <= CFG_LANGUAGE_TW as u8);
        let region = config_byte(CFGU_SecureInfoGetRegion);
        Names { language: usize::from(language.unwrap_or(CFG_LANGUAGE_EN as u8)), region }
    }

    /// The language as the kept file marks it.
    pub fn kept_language(&self) -> u8 {
        u8::try_from(self.language).unwrap_or_default()
    }

    pub fn language(&self) -> usize {
        self.language
    }

    /// The console's region, by number.
    pub fn region(&self) -> Option<u8> {
        self.region
    }

    /// Reads the icon file in one go.
    fn smdh(id: u64, media: Media) -> Result<Vec<u8>, ctru_sys::Result> {
        let archive = [id as u32, (id >> 32) as u32, u32::from(mediatype(media)), 0];
        let mut h: Handle = 0;
        // SAFETY: a live handle slot; both paths outlive the call.
        let code = unsafe {
            FSUSER_OpenFileDirectly(
                &raw mut h,
                ARCHIVE_SAVEDATA_AND_CONTENT,
                binary_path(&archive),
                binary_path(&ICON_PATH),
                u32::from(FS_OPEN_READ),
                0,
            )
        };
        if code < 0 {
            return Err(code);
        }
        let mut smdh = vec![0u8; smdh::SIZE];
        let mut n: u32 = 0;
        // SAFETY: an open file and `smdh.len()` bytes of room.
        let code = unsafe { FSFILE_Read(h, &raw mut n, 0, smdh.as_mut_ptr().cast::<c_void>(), smdh.len() as u32) };
        // SAFETY: closes the file opened above, once.
        let _ = unsafe { FSFILE_Close(h) };
        if code < 0 {
            return Err(code);
        }
        smdh.truncate(n as usize);
        Ok(smdh)
    }

    /// A DSiWare title's DS banner.
    fn ds_banner(id: u64, media: Media) -> Result<Vec<u8>, ctru_sys::Result> {
        let mut bytes = vec![0u8; banner::SIZE];
        // SAFETY: `bytes` has the room the call fills.
        let code = unsafe { FSUSER_GetLegacyBannerData(mediatype(media), id, bytes.as_mut_ptr().cast::<c_void>()) };
        if code < 0 { Err(code) } else { Ok(bytes) }
    }

    fn ds_meta(&self, bytes: &[u8], icons: Icons) -> Meta {
        let names = banner::names(bytes, self.language);
        let icon = |side| banner::icon(bytes, side).map_or_else(|| [].into(), Icon::from);
        let (name, publisher) = names.map_or_default(|n| (n.name, n.publisher));
        let large = if icons == Icons::Both { icon(LARGE_SIDE) } else { [].into() };
        Meta { full_name: name.clone(), name, publisher, small: icon(SMALL_SIDE), large, region: 0 }
    }

    /// The DS card's banner, by ID 0.
    pub fn ds_card(&self) -> Option<Meta> {
        Self::ds_banner(0, Media::GameCard).ok().map(|bytes| self.ds_meta(&bytes, Icons::Both))
    }

    /// The title's icon file or DS banner, read now.
    fn read(id: u64, media: Media) -> Result<Vec<u8>, ctru_sys::Result> {
        if Kind::of(id) == Kind::DsiWare { Self::ds_banner(id, media) } else { Self::smdh(id, media) }
    }

    /// Everything the bytes of `id` tell, with `icons` decoded.
    fn decoded(&self, id: u64, bytes: &[u8], icons: Icons) -> Meta {
        let icon = |size| smdh::icon(bytes, size).map_or_else(|| [].into(), Icon::from);
        match smdh::names(bytes, self.language) {
            _ if Kind::of(id) == Kind::DsiWare => self.ds_meta(bytes, icons),
            Some(names) => Meta {
                full_name: Some(names.long_name).filter(|long| !long.is_empty()).unwrap_or_else(|| names.name.clone()),
                name: names.name,
                publisher: names.publisher,
                small: icon(smdh::IconSize::Small),
                large: if icons == Icons::Both { icon(smdh::IconSize::Large) } else { [].into() },
                region: names.region,
            },
            None => Meta {
                name: String::new(),
                full_name: String::new(),
                publisher: String::new(),
                small: [].into(),
                large: [].into(),
                region: 0,
            },
        }
    }

    /// The whole icon file, read now for a game card.
    pub fn meta(&self, id: u64, media: Media) -> Option<Meta> {
        Self::read(id, media).ok().map(|bytes| self.decoded(id, &bytes, Icons::Both))
    }

    /// What the title list shows of `id`, read now.
    pub fn named(&self, id: u64, media: Media) -> io::Result<Named> {
        Self::read(id, media).map(|bytes| self.decoded(id, &bytes, Icons::Small).named()).map_err(error)
    }
}

/// A title's 48 pixel icon, read now; none without one.
pub fn large_icon(id: u64, media: Media) -> Option<Icon> {
    let bytes = Names::read(id, media).ok()?;
    let large = if Kind::of(id) == Kind::DsiWare {
        banner::icon(&bytes, LARGE_SIDE)
    } else {
        smdh::icon(&bytes, smdh::IconSize::Large)
    };
    large.map(Icon::from)
}

/// A title's whole icon file, as read for its names.
pub fn icon_file(id: u64, media: Media) -> io::Result<Vec<u8>> {
    Names::smdh(id, media).map_err(error)
}

/// A DSiWare title's whole DS banner, read for its names.
pub fn banner_file(id: u64, media: Media) -> io::Result<Vec<u8>> {
    Names::ds_banner(id, media).map_err(error)
}
