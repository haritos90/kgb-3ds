//! The console's own font behind the faces: found, scaled, kept.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use super::Glyph;
use super::cfnt::{Cfnt, Widths};
use super::ink;
use super::sheet::Sheet;

pub use super::cfnt::{FontBytes, Refusal};
pub use super::sheet::Format;

/// Decoded glyphs kept, their bookkeeping counted in.
pub const GLYPH_CACHE_BYTES: usize = 48 * 1024;
/// Code points whose glyph is remembered, one slot each.
pub const LOOKUP_SLOTS: usize = 1024;
/// The full-width space: its advance is the font's em.
const EM_SPACE: u16 = 0x3000;
/// A scaled glyph past this side is not drawn.
const MAX_SIDE: usize = 64;
const SIXTEENTHS: f32 = 16.0;
const ALPHA_MAX: f32 = 255.0;
/// A slot no code point holds yet.
const FREE: Slot = Slot { code: u16::MAX, glyph: ABSENT };
/// A remembered code point the font lacks.
const ABSENT: u16 = u16::MAX;
/// Bookkeeping per kept glyph: map room, doubled, and pixel header.
const ENTRY_BYTES: usize = 2 * (size_of::<Key>() + size_of::<Entry>() + 1) + 2 * size_of::<usize>();

static INSTALLED: OnceLock<SystemFont> = OnceLock::new();

/// A font's facts, for the log.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Summary {
    pub cell_w: u8,
    pub cell_h: u8,
    pub sheet_w: u16,
    pub sheet_h: u16,
    pub sheets: u16,
    pub format: Format,
    pub characters: u32,
}

/// A glyph decoded at one size, pixels as a face's.
#[derive(Clone, Debug)]
pub struct Decoded {
    pub glyph: Glyph,
    pub pixels: Arc<[u8]>,
}

/// A font read once; each glyph decoded at first use.
pub struct SystemFont {
    bytes: Box<dyn FontBytes>,
    font: Cfnt,
    /// The full-width advance, in the font's pixels.
    em: f32,
    kept: Mutex<Kept>,
}

/// One size of one character.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    size_px: u8,
    code: u16,
}

/// A kept glyph, if it decoded, and its last use.
struct Entry {
    decoded: Option<Decoded>,
    used: u64,
}

/// A remembered code point and its glyph.
#[derive(Clone, Copy)]
struct Slot {
    code: u16,
    glyph: u16,
}

#[derive(Default)]
struct Kept {
    /// Filled at the first lookup.
    slots: Vec<Slot>,
    glyphs: HashMap<Key, Entry>,
    /// What `glyphs` costs, as `cost` counts it.
    held: usize,
    /// Counts uses, to find the least recent.
    uses: u64,
    decodes: u64,
}

/// Puts `bytes` behind the faces; the first font stays.
pub fn install(bytes: Box<dyn FontBytes>) -> Result<Summary, Refusal> {
    let font = SystemFont::read(bytes)?;
    let summary = font.summary();
    INSTALLED.get_or_init(|| font);
    Ok(summary)
}

/// The installed font's facts; none before an install.
pub fn installed() -> Option<Summary> {
    INSTALLED.get().map(SystemFont::summary)
}

/// Whether the installed font has `character`.
pub fn has(character: char) -> bool {
    INSTALLED.get().is_some_and(|font| font.has(character))
}

/// `character` at `size_px` from the installed font.
#[inline(never)]
pub(crate) fn glyph(size_px: i32, character: char) -> Option<Decoded> {
    INSTALLED.get()?.glyph(size_px, character)
}

impl SystemFont {
    /// Reads the facts and indexes; nothing is decoded yet.
    pub fn read(bytes: Box<dyn FontBytes>) -> Result<SystemFont, Refusal> {
        let font = Cfnt::read(&*bytes)?;
        let space = font.glyph_index(&*bytes, EM_SPACE).and_then(|index| font.widths(&*bytes, index));
        let em = space.map(|widths| widths.advance).filter(|advance| *advance > 0).unwrap_or(font.sheet.cell_h);
        Ok(SystemFont { bytes, font, em: f32::from(em), kept: Mutex::default() })
    }

    pub fn summary(&self) -> Summary {
        let sheet = &self.font.sheet;
        Summary {
            cell_w: sheet.cell_w,
            cell_h: sheet.cell_h,
            sheet_w: sheet.w,
            sheet_h: sheet.h,
            sheets: sheet.count,
            format: sheet.format,
            characters: self.font.characters,
        }
    }

    pub fn has(&self, character: char) -> bool {
        let code = u16::try_from(u32::from(character)).ok();
        code.and_then(|code| self.font.glyph_index(&*self.bytes, code)).is_some()
    }

    /// `character` at `size_px`, decoded at its first use.
    pub fn glyph(&self, size_px: i32, character: char) -> Option<Decoded> {
        let key = Key { size_px: u8::try_from(size_px).ok()?, code: u16::try_from(u32::from(character)).ok()? };
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.uses += 1;
        let used = kept.uses;
        if let Some(entry) = kept.glyphs.get_mut(&key) {
            entry.used = used;
            return entry.decoded.clone();
        }
        let index = kept.index(key.code, || self.font.glyph_index(&*self.bytes, key.code))?;
        let decoded = self.decode(index, key);
        kept.decodes += 1;
        kept.keep(key, Entry { decoded: decoded.clone(), used });
        decoded
    }

    /// What the kept glyphs and remembered code points cost.
    pub fn held_bytes(&self) -> usize {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.held + kept.slots.len() * size_of::<Slot>()
    }

    /// Glyphs decoded since the font was read.
    pub fn decodes(&self) -> u64 {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner).decodes
    }

    fn decode(&self, index: u16, key: Key) -> Option<Decoded> {
        let (bytes, sheet) = (&*self.bytes, &self.font.sheet);
        let widths = self.font.widths(bytes, index)?;
        let alpha = sheet.alpha(bytes, sheet.cell(index)?, u32::from(widths.glyph_w))?;
        scaled(&alpha, widths, sheet, f32::from(key.size_px) / self.em, key.code)
    }
}

impl Kept {
    /// `code`'s glyph, remembered in its slot; `find` asks the font.
    fn index(&mut self, code: u16, find: impl FnOnce() -> Option<u16>) -> Option<u16> {
        if self.slots.is_empty() {
            self.slots = vec![FREE; LOOKUP_SLOTS];
        }
        let slot = self.slots.get_mut(usize::from(code) % LOOKUP_SLOTS)?;
        if slot.code != code || code == FREE.code {
            *slot = Slot { code, glyph: find().unwrap_or(ABSENT) };
        }
        (slot.glyph != ABSENT).then_some(slot.glyph)
    }

    /// Keeps `entry`, dropping the least recent while over budget.
    fn keep(&mut self, key: Key, entry: Entry) {
        let price = cost(&entry);
        while self.held + price > GLYPH_CACHE_BYTES {
            let oldest = self.glyphs.iter().min_by_key(|(_, kept)| kept.used).map(|(key, _)| *key);
            let Some(gone) = oldest.and_then(|key| self.glyphs.remove(&key)) else { break };
            self.held = self.held.saturating_sub(cost(&gone));
        }
        if self.held + price <= GLYPH_CACHE_BYTES {
            self.held += price;
            self.glyphs.insert(key, entry);
        }
    }
}

fn cost(entry: &Entry) -> usize {
    ENTRY_BYTES + entry.decoded.as_ref().map_or(0, |decoded| decoded.pixels.len())
}

/// Target pixels a scaled cell covers, from pen and baseline.
struct Grid {
    left: i32,
    top: i32,
    w: usize,
    h: usize,
}

/// A cell scaled by area to `scale`, as a glyph.
fn scaled(alpha: &[u8], widths: Widths, sheet: &Sheet, scale: f32, code: u16) -> Option<Decoded> {
    let (w, h) = (usize::from(widths.glyph_w), usize::from(sheet.cell_h));
    let (left, baseline) = (i32::from(widths.left), i32::from(sheet.baseline));
    let advance = (f32::from(widths.advance) * scale * SIXTEENTHS).round();
    let advance = (0.0..=f32::from(u16::MAX)).contains(&advance).then_some(advance as u16)?;
    let blank = Glyph { ch: code, w: 0, h: 0, left: 0, top: 0, advance, inset: 0, off: 0 };
    let from_x = (left as f32 * scale).floor() as i32;
    let from_y = (-baseline as f32 * scale).floor() as i32;
    let grid = Grid {
        left: from_x,
        top: from_y,
        w: usize::try_from(((left + w as i32) as f32 * scale).ceil() as i32 - from_x).ok()?,
        h: usize::try_from(((h as i32 - baseline) as f32 * scale).ceil() as i32 - from_y).ok()?,
    };
    if grid.w > MAX_SIDE || grid.h > MAX_SIDE || alpha.len() != w * h {
        return None;
    }
    if w == 0 || h == 0 || grid.w == 0 || grid.h == 0 {
        return Some(Decoded { glyph: blank, pixels: Arc::from([]) });
    }
    let shares = spread(alpha, w, (left, baseline), scale, &grid);
    let levels: Vec<u8> = shares.iter().map(|share| ink::level(share.round().clamp(0.0, ALPHA_MAX) as u8)).collect();
    trimmed(&levels, &grid, blank)
}

/// Each target pixel's share of the source's ink, by area.
fn spread(alpha: &[u8], w: usize, (left, baseline): (i32, i32), scale: f32, grid: &Grid) -> Vec<f32> {
    let reach = |start: i32| (start as f32 * scale, (start + 1) as f32 * scale);
    let cover = |target: i32, (from, to): (f32, f32)| (to.min((target + 1) as f32) - from.max(target as f32)).max(0.0);
    // Across first: each source row onto the target columns.
    let mut across = vec![0.0; alpha.len() / w * grid.w];
    for (source, row) in alpha.chunks(w).zip(across.chunks_mut(grid.w)) {
        for (x, value) in source.iter().enumerate().filter(|(_, value)| **value > 0) {
            let span = reach(left + x as i32);
            for (column, share) in row.iter_mut().enumerate() {
                *share += f32::from(*value) * cover(grid.left + column as i32, span);
            }
        }
    }
    // Then down: each source row onto the target rows.
    let mut shares = vec![0.0; grid.w * grid.h];
    for (y, row) in across.chunks(grid.w).enumerate() {
        let span = reach(y as i32 - baseline);
        for (line, target) in shares.chunks_mut(grid.w).enumerate() {
            let part = cover(grid.top + line as i32, span);
            if part > 0.0 {
                target.iter_mut().zip(row).for_each(|(share, value)| *share += value * part);
            }
        }
    }
    shares
}

/// `levels` in their smallest box, two pixels a byte.
fn trimmed(levels: &[u8], grid: &Grid, blank: Glyph) -> Option<Decoded> {
    let rows: Vec<&[u8]> = levels.chunks(grid.w).collect();
    let is_inked = |row: &&[u8]| row.iter().any(|level| *level > 0);
    let Some(first) = rows.iter().position(is_inked) else {
        return Some(Decoded { glyph: blank, pixels: Arc::from([]) });
    };
    let last = rows.iter().rposition(is_inked).unwrap_or(first);
    let inked = |x: &usize| rows.iter().any(|row| row.get(*x).is_some_and(|level| *level > 0));
    let left = (0..grid.w).find(inked).unwrap_or(0);
    let right = (0..grid.w).rfind(inked).unwrap_or(left);
    let kept = rows.get(first..=last).unwrap_or_default();
    let box_levels: Vec<u8> = kept.iter().flat_map(|row| row.get(left..=right).unwrap_or_default()).copied().collect();
    let pixels: Vec<u8> = box_levels.chunks(2).map(|pair| pair[0] << 4 | pair.get(1).copied().unwrap_or(0)).collect();
    let glyph = Glyph {
        w: u8::try_from(right - left + 1).ok()?,
        h: u8::try_from(last - first + 1).ok()?,
        left: i8::try_from(grid.left + left as i32).ok()?,
        top: i8::try_from(-(grid.top + first as i32)).ok()?,
        ..blank
    };
    Some(Decoded { glyph, pixels: pixels.into() })
}

#[cfg(test)]
mod tests;
