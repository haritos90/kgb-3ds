//! Pre-validation of Vorbis I setup packets before decoding.

use std::io;

use crate::music::damaged;

const VORBIS_SETUP_HEAD: &[u8; 7] = b"\x05vorbis";
const CODEBOOK_SYNC: u32 = 0x56_4342;
const MAX_CODEWORD_LEN: u32 = 32;
const MAX_CODEBOOK_ENTRIES: u32 = 16_384;
const MAX_TOTAL_ENTRIES: usize = 65_536;
const MAX_CODEBOOK_VQ_VALUES: u64 = 65_536;
const MAX_TOTAL_VQ_VALUES: usize = 262_144;

#[derive(Clone, Copy)]
struct CodebookMeta {
    dimensions: u16,
    lookup_type: u8,
    has_tree: bool,
}

struct BitReader<'a> {
    bytes: &'a [u8],
    bit_pos: u64,
}

impl<'a> BitReader<'a> {
    fn new(bytes: &'a [u8]) -> BitReader<'a> {
        BitReader { bytes, bit_pos: 0 }
    }

    fn total_bits(&self) -> u64 {
        (self.bytes.len() as u64).saturating_mul(8)
    }

    fn skip_bits(&mut self, count: u64) -> io::Result<()> {
        let next = self.bit_pos.checked_add(count).ok_or_else(damaged)?;
        if next > self.total_bits() {
            return Err(damaged());
        }
        self.bit_pos = next;
        Ok(())
    }

    fn read_bit(&mut self) -> io::Result<bool> {
        Ok(self.read_u32(1)? != 0)
    }

    fn read_u32(&mut self, bits: u8) -> io::Result<u32> {
        if bits == 0 {
            return Ok(0);
        }
        let end = self.bit_pos.checked_add(u64::from(bits)).ok_or_else(damaged)?;
        if end > self.total_bits() {
            return Err(damaged());
        }
        let mut value = 0u32;
        for shift in 0..bits {
            let at = self.bit_pos + u64::from(shift);
            let byte = self.bytes[(at / 8) as usize];
            if (byte >> (at & 7)) & 1 != 0 {
                value |= 1u32 << shift;
            }
        }
        self.bit_pos = end;
        Ok(value)
    }
}

fn ilog(value: u32) -> u8 {
    (32 - value.leading_zeros()) as u8
}

fn lookup1_values(entries: u32, dimensions: u16) -> u32 {
    if entries == 0 {
        return 0;
    }
    if dimensions == 1 {
        return entries;
    }
    if dimensions >= 32 {
        return 1;
    }
    let exp = u32::from(dimensions);
    let target = u64::from(entries);
    let mut lo = 1u64;
    let mut hi = target;
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let fits = mid.checked_pow(exp).is_some_and(|pow| pow <= target);
        if fits {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo as u32
}

fn read_codebooks(reader: &mut BitReader<'_>) -> io::Result<Vec<CodebookMeta>> {
    let count = reader.read_u32(8)? as usize + 1;
    let mut books = Vec::with_capacity(count);
    let mut total_entries = 0usize;
    let mut total_vq = 0usize;

    for _ in 0..count {
        if reader.read_u32(24)? != CODEBOOK_SYNC {
            return Err(damaged());
        }
        let dimensions = reader.read_u32(16)? as u16;
        let entries = reader.read_u32(24)?;
        if entries > MAX_CODEBOOK_ENTRIES {
            return Err(damaged());
        }
        total_entries =
            total_entries.checked_add(entries as usize).filter(|&sum| sum <= MAX_TOTAL_ENTRIES).ok_or_else(damaged)?;

        let used = read_codeword_lengths(reader, entries)?;
        let lookup_type = reader.read_u32(4)? as u8;
        if lookup_type > 2 {
            return Err(damaged());
        }
        if lookup_type != 0 {
            if dimensions == 0 {
                return Err(damaged());
            }
            reader.skip_bits(64)?;
            let value_bits = u64::from(reader.read_u32(4)? + 1);
            reader.skip_bits(1)?;
            let vq_elems = u64::from(entries) * u64::from(dimensions);
            if vq_elems > MAX_CODEBOOK_VQ_VALUES {
                return Err(damaged());
            }
            total_vq = total_vq
                .checked_add(vq_elems as usize)
                .filter(|&sum| sum <= MAX_TOTAL_VQ_VALUES)
                .ok_or_else(damaged)?;
            let lookup_values =
                if lookup_type == 1 { u64::from(lookup1_values(entries, dimensions)) } else { vq_elems };
            let skip = lookup_values.checked_mul(value_bits).ok_or_else(damaged)?;
            reader.skip_bits(skip)?;
        }
        books.push(CodebookMeta { dimensions, lookup_type, has_tree: used > 0 });
    }
    Ok(books)
}

fn read_codeword_lengths(reader: &mut BitReader<'_>, entries: u32) -> io::Result<u32> {
    if !reader.read_bit()? {
        if !reader.read_bit()? {
            reader.skip_bits(u64::from(entries) * 5)?;
            return Ok(entries);
        }
        let mut used = 0u32;
        for _ in 0..entries {
            if reader.read_bit()? {
                reader.skip_bits(5)?;
                used += 1;
            }
        }
        return Ok(used);
    }

    let mut current_length = reader.read_u32(5)? + 1;
    let mut current_entry = 0u32;
    while current_entry < entries {
        if current_length > MAX_CODEWORD_LEN {
            return Err(damaged());
        }
        let number = reader.read_u32(ilog(entries - current_entry))?;
        current_entry = current_entry.checked_add(number).filter(|&next| next <= entries).ok_or_else(damaged)?;
        current_length += 1;
    }
    Ok(entries)
}

fn validate_floor0(reader: &mut BitReader<'_>, codebooks: &[CodebookMeta]) -> io::Result<()> {
    let order = reader.read_u32(8)?;
    let rate = reader.read_u32(16)?;
    let bark_map_size = reader.read_u32(16)?;
    let amplitude_bits = reader.read_u32(6)?;
    reader.skip_bits(8)?;
    let book_count = reader.read_u32(4)? + 1;
    if order < 3 || rate == 0 || bark_map_size == 0 || amplitude_bits >= 31 {
        return Err(damaged());
    }
    for _ in 0..book_count {
        let index = reader.read_u32(8)? as usize;
        let meta = codebooks.get(index).ok_or_else(damaged)?;
        if !meta.has_tree || meta.dimensions == 0 {
            return Err(damaged());
        }
    }
    Ok(())
}

fn validate_floor1(reader: &mut BitReader<'_>, codebooks: &[CodebookMeta]) -> io::Result<()> {
    let partitions = reader.read_u32(5)? as usize;
    let mut part_classes = [0u8; 32];
    let mut max_class: i8 = -1;
    for slot in &mut part_classes[..partitions] {
        let class = reader.read_u32(4)? as u8;
        *slot = class;
        max_class = max_class.max(class as i8);
    }
    let class_count = usize::try_from(max_class + 1).unwrap_or(0);
    let mut class_dims = [0u8; 16];
    for dim in &mut class_dims[..class_count] {
        *dim = reader.read_u32(3)? as u8 + 1;
        let subclasses = reader.read_u32(2)? as u8;
        if subclasses != 0 {
            let master = reader.read_u32(8)? as usize;
            if !codebooks.get(master).is_some_and(|meta| meta.has_tree) {
                return Err(damaged());
            }
        }
        for _ in 0..(1u8 << subclasses) {
            let book = reader.read_u32(8)? as i16 - 1;
            if book >= 0 && !codebooks.get(book as usize).is_some_and(|meta| meta.has_tree) {
                return Err(damaged());
            }
        }
    }
    reader.skip_bits(2)?;
    let rangebits = reader.read_u32(4)?;
    let mut values = 2u16;
    for &class in &part_classes[..partitions] {
        values += u16::from(class_dims[usize::from(class)]);
    }
    if values > 65 {
        return Err(damaged());
    }
    reader.skip_bits(u64::from(values - 2) * u64::from(rangebits))
}

fn validate_floors(reader: &mut BitReader<'_>, codebooks: &[CodebookMeta]) -> io::Result<u32> {
    let count = reader.read_u32(6)? + 1;
    for _ in 0..count {
        match reader.read_u32(16)? {
            0 => validate_floor0(reader, codebooks)?,
            1 => validate_floor1(reader, codebooks)?,
            _ => return Err(damaged()),
        }
    }
    Ok(count)
}

fn validate_residues(reader: &mut BitReader<'_>, codebooks: &[CodebookMeta]) -> io::Result<u32> {
    let count = reader.read_u32(6)? + 1;
    for _ in 0..count {
        if reader.read_u32(16)? > 2 {
            return Err(damaged());
        }
        let begin = reader.read_u32(24)?;
        let end = reader.read_u32(24)?;
        if begin > end {
            return Err(damaged());
        }
        reader.skip_bits(24)?;
        let classes = reader.read_u32(6)? as usize + 1;
        let classbook = reader.read_u32(8)? as usize;
        let class_meta = codebooks.get(classbook).ok_or_else(damaged)?;
        if !class_meta.has_tree || class_meta.dimensions == 0 {
            return Err(damaged());
        }
        let mut cascades = [0u8; 64];
        for slot in &mut cascades[..classes] {
            let low = reader.read_u32(3)? as u8;
            let high = if reader.read_bit()? { reader.read_u32(5)? as u8 } else { 0 };
            *slot = (high << 3) | low;
        }
        for &cascade in &cascades[..classes] {
            for pass in 0..7u8 {
                if cascade & (1 << pass) != 0 {
                    let index = reader.read_u32(8)? as usize;
                    let meta = codebooks.get(index).ok_or_else(damaged)?;
                    if !meta.has_tree || meta.lookup_type == 0 || meta.dimensions == 0 {
                        return Err(damaged());
                    }
                }
            }
            // Bit 7 indexes codebook 0 in lewton.
            if cascade & 0x80 != 0 {
                let meta = codebooks.first().ok_or_else(damaged)?;
                if !meta.has_tree || meta.lookup_type == 0 || meta.dimensions == 0 {
                    return Err(damaged());
                }
            }
        }
    }
    Ok(count)
}

fn validate_mappings_and_modes(
    reader: &mut BitReader<'_>,
    audio_channels: u8,
    floor_count: u32,
    residue_count: u32,
) -> io::Result<()> {
    let mapping_count = reader.read_u32(6)? + 1;
    let chan_ilog = ilog(u32::from(audio_channels.saturating_sub(1)));
    for _ in 0..mapping_count {
        if reader.read_u32(16)? != 0 {
            return Err(damaged());
        }
        let submaps = if reader.read_bit()? { reader.read_u32(4)? + 1 } else { 1 };
        if reader.read_bit()? {
            let steps = reader.read_u32(8)? + 1;
            for _ in 0..steps {
                let mag = reader.read_u32(chan_ilog)? as u8;
                let ang = reader.read_u32(chan_ilog)? as u8;
                if mag == ang || mag >= audio_channels || ang >= audio_channels {
                    return Err(damaged());
                }
            }
        }
        if reader.read_u32(2)? != 0 {
            return Err(damaged());
        }
        if submaps > 1 {
            for _ in 0..audio_channels {
                if reader.read_u32(4)? >= submaps {
                    return Err(damaged());
                }
            }
        }
        for _ in 0..submaps {
            reader.skip_bits(8)?;
            let floor = reader.read_u32(8)?;
            let residue = reader.read_u32(8)?;
            if floor >= floor_count || residue >= residue_count {
                return Err(damaged());
            }
        }
    }

    let mode_count = reader.read_u32(6)? + 1;
    for _ in 0..mode_count {
        reader.skip_bits(1)?;
        if reader.read_u32(16)? != 0 || reader.read_u32(16)? != 0 || reader.read_u32(8)? >= mapping_count {
            return Err(damaged());
        }
    }
    if !reader.read_bit()? {
        return Err(damaged());
    }
    Ok(())
}

/// Checks a Vorbis setup packet before decoding.
pub(super) fn validate_setup_packet(packet: &[u8], audio_channels: u8) -> io::Result<()> {
    if packet.len() < VORBIS_SETUP_HEAD.len() || &packet[..7] != VORBIS_SETUP_HEAD {
        return Err(damaged());
    }
    let mut reader = BitReader::new(&packet[7..]);
    let codebooks = read_codebooks(&mut reader)?;
    let time_count = reader.read_u32(6)? + 1;
    for _ in 0..time_count {
        if reader.read_u32(16)? != 0 {
            return Err(damaged());
        }
    }
    let floor_count = validate_floors(&mut reader, &codebooks)?;
    let residue_count = validate_residues(&mut reader, &codebooks)?;
    validate_mappings_and_modes(&mut reader, audio_channels, floor_count, residue_count)
}
