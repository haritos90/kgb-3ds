//! Finding a place in an OGG/Vorbis song.

use std::io;

use lewton::audio::PreviousWindowRight;

use super::OggState;
use super::page::{Held, ScanSpan, find_page};
use crate::music::damaged;

const SEEK_BISECT_MAX: usize = 20;
/// Frames decoded unheard on the way to a place.
const SKIP_FRAMES_MAX: u64 = 1 << 21;

/// Where a song stood before a seek.
struct Stood {
    demux: Held,
    pwr: PreviousWindowRight,
    cur_absgp: Option<u64>,
    bad_packets: usize,
    pcm: Vec<i16>,
    pcm_pos: usize,
}

impl OggState {
    fn hold(&mut self) -> Stood {
        Stood {
            demux: self.demux.hold(),
            pwr: std::mem::replace(&mut self.pwr, PreviousWindowRight::new()),
            cur_absgp: self.cur_absgp,
            bad_packets: self.bad_packets,
            pcm: std::mem::take(&mut self.pcm),
            pcm_pos: self.pcm_pos,
        }
    }

    fn take_back(&mut self, stood: Stood) {
        self.demux.take_back(stood.demux);
        self.pwr = stood.pwr;
        (self.cur_absgp, self.bad_packets) = (stood.cur_absgp, stood.bad_packets);
        (self.pcm, self.pcm_pos) = (stood.pcm, stood.pcm_pos);
    }

    pub(super) fn seek_to(&mut self, frame: u64, left: &mut u64) -> io::Result<u64> {
        let stood = self.hold();
        self.demux.cursor.allow(*left);
        let sought = self.find_frame(frame);
        *left = self.demux.cursor.allowed();
        if sought.is_err() {
            self.take_back(stood);
        }
        sought
    }

    fn bisect_page(&mut self, target: u64) -> io::Result<(u64, u64)> {
        let mut best_pos = self.first_audio;
        let mut best_gp = 0u64;
        let mut lo = self.first_audio;
        let mut hi = self.demux.cursor.size();
        let mut scratch = Vec::new();
        let mut body = Vec::new();
        let mut bad_pages = 0;
        for _ in 0..SEEK_BISECT_MAX {
            if lo >= hi || hi - lo < 1024 {
                break;
            }
            let mid = lo + (hi - lo) / 2;
            let span = ScanSpan { from: mid, limit: hi, serial: self.demux.serial };
            let found = find_page(&mut self.demux.cursor, span, &mut scratch, &mut body, &mut bad_pages)?;
            let Some((page_off, next_off, absgp)) = found else {
                hi = mid;
                continue;
            };
            if absgp <= target {
                best_pos = page_off;
                best_gp = absgp;
                lo = next_off;
            } else {
                hi = mid;
            }
        }
        Ok((best_pos, best_gp))
    }

    fn warm_up_at(&mut self, best_pos: u64, best_gp: u64) -> io::Result<()> {
        self.reset_at(best_pos, true, None);
        while let Some(packet) = self.demux.next_packet()? {
            if self.demux.take_resynced() {
                self.pwr = PreviousWindowRight::new();
                self.cur_absgp = None;
                if let Some(samples) = self.try_decode_packet(&packet)?
                    && !samples.is_empty()
                {
                    self.pcm = samples;
                    self.pcm_pos = 0;
                }
                break;
            }
            if packet.page_offset == best_pos {
                let decoded = self.try_decode_packet(&packet)?.is_some();
                if packet.last_in_page {
                    if decoded {
                        self.cur_absgp = Some(best_gp);
                    }
                    break;
                }
            } else {
                self.cur_absgp = Some(best_gp);
                if let Some(samples) = self.try_decode_packet(&packet)?
                    && !samples.is_empty()
                {
                    self.pcm = samples;
                    self.pcm_pos = 0;
                }
                break;
            }
        }
        Ok(())
    }

    fn find_frame(&mut self, frame: u64) -> io::Result<u64> {
        let target = self.format.frames.map_or(frame, |total| frame.min(total));
        if target == 0 {
            self.reset_at(self.first_audio, false, Some(0));
            return Ok(0);
        }
        if self.format.frames.is_some_and(|total| target >= total) {
            self.reset_at(self.demux.cursor.size(), false, Some(target));
            return Ok(target);
        }

        let (best_pos, best_gp) = self.bisect_page(target)?;
        if best_pos > self.first_audio {
            self.warm_up_at(best_pos, best_gp)?;
        } else {
            self.reset_at(self.first_audio, false, Some(0));
        }

        let mut skip = target.saturating_sub(best_gp);
        if skip > SKIP_FRAMES_MAX {
            return Err(damaged());
        }
        while skip > 0 {
            let ready = self.pcm_frames().saturating_sub(self.pcm_pos);
            if ready > 0 {
                let take = ready.min(usize::try_from(skip).unwrap_or(usize::MAX));
                self.pcm_pos += take;
                skip -= take as u64;
            } else if !self.decode_next_packet()? {
                return Ok(target.saturating_sub(skip));
            }
        }
        Ok(target)
    }
}
