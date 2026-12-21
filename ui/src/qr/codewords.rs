//! Codewords out of a module square: placement, masks, blocks.

use super::modules::Modules;
use super::reed_solomon;
use super::tables::{Blocks, MAX_BLOCK, TIMING_LINE, VERSION_INFO_FROM, alignment_centres, codewords, side};

/// Finder, separator and format modules in each corner.
const CORNER: usize = 9;
const ALIGNMENT_RADIUS: usize = 2;
const ALIGNMENT_SIDE: usize = 5;

/// Marks the modules that carry no data.
pub fn mark_functions(version: u8, functions: &mut Modules) {
    let side = side(version);
    functions.reset(side);
    functions.fill(0, 0, CORNER, CORNER);
    functions.fill(side - CORNER + 1, 0, CORNER - 1, CORNER);
    functions.fill(0, side - CORNER + 1, CORNER, CORNER - 1);
    functions.fill(TIMING_LINE, 0, 1, side);
    functions.fill(0, TIMING_LINE, side, 1);
    let (centres, count) = alignment_centres(version);
    let centres = &centres[..count];
    let last = count.saturating_sub(1);
    for (row, y) in centres.iter().enumerate() {
        for (column, x) in centres.iter().enumerate() {
            let under_finder = (row == 0 && (column == 0 || column == last)) || (column == 0 && row == last);
            if !under_finder {
                functions.fill(x - ALIGNMENT_RADIUS, y - ALIGNMENT_RADIUS, ALIGNMENT_SIDE, ALIGNMENT_SIDE);
            }
        }
    }
    if version >= VERSION_INFO_FROM {
        functions.fill(side - 11, 0, 3, 6);
        functions.fill(0, side - 11, 6, 3);
    }
}

/// Whether mask `mask` flips the module at `x`, `y`.
pub fn mask_flips(mask: u8, x: usize, y: usize) -> bool {
    match mask {
        0 => (x + y) % 2 == 0,
        1 => y % 2 == 0,
        2 => x % 3 == 0,
        3 => (x + y) % 3 == 0,
        4 => (x / 3 + y / 2) % 2 == 0,
        5 => (x * y) % 2 + (x * y) % 3 == 0,
        6 => ((x * y) % 2 + (x * y) % 3) % 2 == 0,
        _ => ((x + y) % 2 + (x * y) % 3) % 2 == 0,
    }
}

/// Data modules in reading order: right to left, zigzagging.
pub fn data_places(functions: &Modules) -> impl Iterator<Item = (usize, usize)> + '_ {
    let side = functions.side();
    let pairs = (0..side / 2).map(move |pair| {
        let right = side - 1 - 2 * pair;
        // The vertical timing pattern shifts the pairs left of it.
        (pair, if right <= TIMING_LINE { right - 1 } else { right })
    });
    let modules = pairs.flat_map(move |(pair, right)| {
        (0..side).flat_map(move |step| {
            let y = if pair % 2 == 0 { side - 1 - step } else { step };
            [(right, y), (right - 1, y)]
        })
    });
    modules.filter(|(x, y)| !functions.is_dark(*x, *y))
}

/// Reads the masked codewords into `out`; gives how many.
pub fn read(modules: &Modules, functions: &Modules, mask: u8, out: &mut [u8]) -> usize {
    let count = codewords_of(modules.side()).min(out.len());
    out[..count].fill(0);
    let bits = data_places(functions).take(count * 8).enumerate();
    bits.filter(|(_, (x, y))| modules.is_dark(*x, *y) != mask_flips(mask, *x, *y))
        .for_each(|(bit, _)| out[bit / 8] |= 0x80 >> (bit % 8));
    count
}

fn codewords_of(side: usize) -> usize {
    let version = (side.saturating_sub(17) / 4) as u8;
    codewords(version)
}

/// Where block `block`'s codeword `at` sits in the interleaved stream.
pub fn interleaved(blocks: Blocks, block: usize, at: usize) -> usize {
    let data = blocks.data_codewords();
    if at < blocks.short_data {
        at * blocks.count + block
    } else if at < blocks.data_in(block) {
        blocks.short_data * blocks.count + block - blocks.short_count
    } else {
        data + (at - blocks.data_in(block)) * blocks.count + block
    }
}

/// Corrects each block into `data`; none if any block fails.
pub fn correct(stream: &[u8], blocks: Blocks, data: &mut [u8]) -> Option<usize> {
    let mut block = [0u8; MAX_BLOCK];
    let mut written = 0;
    for index in 0..blocks.count {
        let length = blocks.data_in(index) + blocks.ecc;
        if length > MAX_BLOCK {
            return None;
        }
        for (at, byte) in block[..length].iter_mut().enumerate() {
            *byte = *stream.get(interleaved(blocks, index, at))?;
        }
        reed_solomon::correct(&mut block[..length], blocks.ecc, blocks.correctable)?;
        let kept = blocks.data_in(index);
        data.get_mut(written..written + kept)?.copy_from_slice(&block[..kept]);
        written += kept;
    }
    Some(written)
}
