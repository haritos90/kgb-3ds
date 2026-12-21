//! The console's shared font, lent to the faces that ask.

use std::ffi::c_void;
use std::io;

use ctru_sys::{MEMPERM_READ, MemInfo, PageInfo, fontEnsureMapped, fontGetSystemFont, svcQueryMemory};
use server::failure::{Failure, Fault};
use server::state::Note;
use ui::font::system::{self, FontBytes, Summary};

use super::result::check;
use crate::language;

/// Characters the log line asks the font about.
const PROBES: [char; 5] = ['あ', '漢', '汉', '한', '个'];

/// The mapped font: its header to its block's end, read-only.
struct Shared {
    start: usize,
    size: usize,
}

impl FontBytes for Shared {
    fn size(&self) -> usize {
        self.size
    }

    fn read_at(&self, at: usize, out: &mut [u8]) -> bool {
        let fits = at.checked_add(out.len()).is_some_and(|end| end <= self.size);
        if fits {
            let from = (self.start + at) as *const c_void;
            // SAFETY: the block stays mapped; both ends hold `out.len()` bytes.
            unsafe { libc::memcpy(out.as_mut_ptr().cast(), from, out.len()) };
        }
        fits
    }
}

/// Maps the shared font and lends it to the faces.
pub fn lend() -> Note {
    let refused = |refusal: system::Refusal| Fault { failure: Failure::InvalidData, detail: Some(refusal.to_string()) };
    match mapped().map(|shared| system::install(Box::new(shared))) {
        Ok(Ok(summary)) => read(&summary),
        Ok(Err(refusal)) => Note::system_font_unread(refused(refusal)),
        Err(error) => Note::system_font_unread(Fault::of_io(&error)),
    }
}

/// The font's place, and how far its readable block reaches.
fn mapped() -> io::Result<Shared> {
    // SAFETY: maps the shared font read-only; takes nothing.
    check(unsafe { fontEnsureMapped() })?;
    // SAFETY: returns the font mapped above; takes nothing.
    let start = unsafe { fontGetSystemFont() } as usize;
    let (mut info, mut page) = (MemInfo::default(), PageInfo::default());
    // SAFETY: both pointers are to live locals.
    check(unsafe { svcQueryMemory(&raw mut info, &raw mut page, start as u32) })?;
    let end = info.base_addr as usize + info.size as usize;
    let is_readable = start != 0 && info.perm & MEMPERM_READ != 0 && end > start;
    is_readable.then(|| Shared { start, size: end - start }).ok_or_else(|| Failure::InvalidData.invalid())
}

/// The line describing the font, and which probes it draws.
fn read(summary: &Summary) -> Note {
    let listed = |is_held: bool| {
        let chosen: Vec<String> =
            PROBES.iter().filter(|probe| system::has(**probe) == is_held).map(char::to_string).collect();
        if chosen.is_empty() { language::UNKNOWN.to_string() } else { chosen.join(" ") }
    };
    Note::system_font_read(
        &format!("{}×{}", summary.cell_w, summary.cell_h),
        u64::from(summary.sheets),
        &format!("{}×{}", summary.sheet_w, summary.sheet_h),
        summary.format.name(),
        u64::from(summary.characters),
        &listed(true),
        &listed(false),
    )
}
