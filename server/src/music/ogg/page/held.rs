//! What a demuxer held before a seek.

use std::collections::VecDeque;
use std::mem::{replace, take};

use super::{OggDemux, OggPacket, SyncMode};

pub(in crate::music::ogg) struct Held {
    at: u64,
    packets: VecDeque<OggPacket>,
    partial: Vec<u8>,
    partial_total: usize,
    after_seek: bool,
    ended: bool,
    mode: SyncMode,
}

impl OggDemux {
    /// Hands out all it holds; resyncing starts afresh.
    pub(in crate::music::ogg) fn hold(&mut self) -> Held {
        Held {
            at: self.cursor.position(),
            packets: take(&mut self.packets),
            partial: take(&mut self.partial),
            partial_total: take(&mut self.partial_total),
            after_seek: self.after_seek,
            ended: self.ended,
            mode: replace(&mut self.mode, SyncMode::Resync { bad_pages: 0, skip_bytes: 0, resynced: false }),
        }
    }

    pub(in crate::music::ogg) fn take_back(&mut self, held: Held) {
        self.cursor.seek_to(held.at);
        (self.packets, self.partial, self.partial_total) = (held.packets, held.partial, held.partial_total);
        (self.after_seek, self.ended, self.mode) = (held.after_seek, held.ended, held.mode);
    }
}
