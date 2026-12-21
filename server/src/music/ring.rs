//! The blocks of sound between the decoder and the output.

use super::Format;

/// Blocks in the ring, played in turn.
pub const BLOCKS: usize = 12;
/// Frames in a block; twelve hold 1.67 seconds.
pub const BLOCK_FRAMES: usize = 6144;

/// What a filled block holds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Piece {
    /// The song's index in the queue's tracks.
    pub track: usize,
    /// Monotonic id for each started song instance.
    pub song_seq: u64,
    /// Shuffled queue round this block belongs to.
    pub round: u64,
    /// The song's frame the block starts at.
    pub start: u64,
    pub frames: usize,
    pub format: Format,
}

/// A refused fill: every block still waits.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Full;

/// Blocks filled in order and played in the same order.
#[derive(Debug)]
pub struct Ring {
    pieces: Box<[Option<Piece>; BLOCKS]>,
    /// The block played first, and how many wait.
    oldest: usize,
    held: usize,
    /// Times the output ran dry before the song's end.
    underruns: u32,
}

impl Default for Ring {
    fn default() -> Ring {
        Ring { pieces: Box::new([None; BLOCKS]), oldest: 0, held: 0, underruns: 0 }
    }
}

impl Ring {
    /// The block to fill next; none while every block waits.
    pub fn free(&self) -> Option<usize> {
        (self.held < BLOCKS).then_some((self.oldest + self.held) % BLOCKS)
    }

    /// Hands block `free()` its piece; refused when full.
    pub fn fill(&mut self, piece: Piece) -> Result<usize, Full> {
        let block = self.free().ok_or(Full)?;
        self.pieces[block] = Some(piece);
        self.held += 1;
        Ok(block)
    }

    /// The block playing now and its piece.
    pub fn playing(&self) -> Option<(usize, Piece)> {
        self.pieces[self.oldest].filter(|_| self.held > 0).map(|piece| (self.oldest, piece))
    }

    /// The oldest block has been played; its piece.
    pub fn played(&mut self) -> Option<Piece> {
        let (block, piece) = self.playing()?;
        self.pieces[block] = None;
        self.oldest = (block + 1) % BLOCKS;
        self.held -= 1;
        Some(piece)
    }

    /// The pieces in the order they play.
    pub fn waiting(&self) -> impl Iterator<Item = (usize, Piece)> + '_ {
        (0..self.held).filter_map(|i| {
            let block = (self.oldest + i) % BLOCKS;
            self.pieces[block].map(|piece| (block, piece))
        })
    }

    pub fn len(&self) -> usize {
        self.held
    }

    pub fn is_empty(&self) -> bool {
        self.held == 0
    }

    /// Drops every piece and skips past in-flight blocks.
    pub fn clear(&mut self) {
        self.pieces.fill(None);
        self.oldest = (self.oldest + 2) % BLOCKS;
        self.held = 0;
    }

    /// Notes that the output ran dry while sound was due.
    pub fn starved(&mut self) {
        self.underruns += 1;
    }

    pub fn underruns(&self) -> u32 {
        self.underruns
    }
}

#[cfg(test)]
mod tests;
