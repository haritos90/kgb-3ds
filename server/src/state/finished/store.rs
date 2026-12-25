//! The Done file: saving and restoring finished rows.

use std::io;
use std::sync::atomic::Ordering;
use std::time::Instant;

mod format;

#[cfg(test)]
use std::time::Duration;

#[cfg(test)]
use super::SaveNote;
use super::{FINISHED_KEPT, Finished, FinishedInstall, FinishedJob, JobEnd, Listed};
use crate::VERSION;
use crate::card;
#[cfg(test)]
use crate::config::Check;
use crate::failure::{Failure, Fault};
use crate::lock::LockExt;
use crate::period::DONE_LIST_STILL;
use crate::platform::Fs;
#[cfg(test)]
use crate::state::{Job, Versions};
use crate::state::{Kind, Note, State, Transfer};
use crate::storage::DONE_FILE;
use crate::version::Version;
#[cfg(test)]
use format::{DETAIL_BYTES_MAX, END, FIELD, MAGIC, TEXT_BYTES_MAX, install_line, row};
use format::{decode, encode};

/// Most bytes read back.
pub const FILE_BYTES_MAX: u64 = 256 << 10;

/// Where the list stood when it was last looked at.
pub(in crate::state) struct Still {
    stamp: u32,
    since: Instant,
    /// The stamp a write was last started for.
    tried: u32,
}

impl Still {
    pub(in crate::state) fn new(now: Instant) -> Still {
        Still { stamp: 0, since: now, tried: 0 }
    }
}

/// What a row reads as once the app starts again.
fn settled(row: Finished, is_release_waiting: bool) -> Finished {
    let Finished::Job(mut ended) = row else { return row };
    let is_current = |version: &str| Version::parse(version) > Version::parse(VERSION);
    ended.end = match ended.end {
        JobEnd::Newer(version) if !is_current(&version) => JobEnd::Done,
        JobEnd::Ready if !is_release_waiting => JobEnd::Done,
        end => end,
    };
    Finished::Job(ended)
}

/// The row for a job still listed at exit.
fn cut_short(transfer: &Transfer) -> Finished {
    let interrupted = Fault::from(Failure::Interrupted);
    match transfer.job().package() {
        Some(name) => {
            let took = transfer.started().elapsed();
            let size = transfer.total().max(transfer.moved());
            let install = FinishedInstall::new(name, size, took, Some(interrupted));
            Finished::Install(FinishedInstall { versions: transfer.versions(), peer: transfer.peer(), ..install })
        }
        None => Finished::Job(FinishedJob::new(transfer, JobEnd::Failed(interrupted))),
    }
}

impl State {
    /// Puts the file's rows first; `is_release_waiting` keeps Ready rows.
    pub fn restore_finished(&self, fs: &dyn Fs, is_release_waiting: bool) {
        let bytes = match card::read_kept(fs, DONE_FILE, FILE_BYTES_MAX) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return,
            Err(error) => return self.start_empty(Note::done_list_not_read(Fault::of_io(&error))),
        };
        let Some(rows) = decode(&bytes) else {
            return self.start_empty(Note::done_list_not_read(Failure::InvalidData));
        };
        let mut finished = self.finished.locked();
        let own = std::mem::take(&mut finished.items);
        let mut all: Vec<Listed> =
            rows.into_iter().map(|row| finished.number(settled(row, is_release_waiting))).collect();
        all.extend(own);
        let excess = all.len().saturating_sub(FINISHED_KEPT);
        for dropped in all.iter().take(excess) {
            if let Finished::Job(ended) = &dropped.row {
                finished.evicted_seq = finished.evicted_seq.max(ended.seq);
            }
        }
        finished.items.extend(all.into_iter().skip(excess));
        let stamp = self.finished_stamp.fetch_add(1, Ordering::Relaxed) + 1;
        self.finished_kept.store(stamp, Ordering::Relaxed);
    }

    /// Logs `note`; the changed list replaces the file.
    fn start_empty(&self, note: Note) {
        self.log(note);
        self.finished_stamp.fetch_add(1, Ordering::Relaxed);
    }

    /// Whether a changed list stood still, jobless, long enough.
    pub fn is_finished_due(&self, now: Instant) -> bool {
        let is_idle = self.transfer_count() == 0;
        let stamp = self.finished_stamp();
        let mut still = self.finished_still.locked();
        if still.stamp != stamp {
            (still.stamp, still.since) = (stamp, now);
            return false;
        }
        let is_due = is_idle
            && stamp != still.tried
            && stamp != self.finished_kept.load(Ordering::Relaxed)
            && now.duration_since(still.since) >= DONE_LIST_STILL;
        if is_due {
            still.tried = stamp;
        }
        is_due
    }

    /// Writes a changed list; closing adds listed jobs as interrupted.
    pub fn save_finished(&self, fs: &dyn Fs, is_closing: bool) -> io::Result<bool> {
        let _writing = self.finished_write.locked();
        let mut listed = if is_closing { self.transfers() } else { Vec::new() };
        // A check cut short is no news next time.
        listed.retain(|transfer| transfer.job().kind != Kind::Check);
        let cut: Vec<Finished> = listed.iter().map(|transfer| cut_short(transfer)).collect();
        let (stamp, mut rows) = {
            let finished = self.finished.locked();
            (self.finished_stamp.load(Ordering::Relaxed), finished.rows().cloned().collect::<Vec<_>>())
        };
        if cut.is_empty() && stamp == self.finished_kept.load(Ordering::Relaxed) {
            return Ok(false);
        }
        rows.extend(cut);
        let excess = rows.len().saturating_sub(FINISHED_KEPT);
        rows.drain(..excess);
        card::write_whole(fs, DONE_FILE, encode(&rows).as_bytes())?;
        self.finished_kept.store(stamp, Ordering::Relaxed);
        Ok(true)
    }

    /// The undo entries finished jobs offer to bring back.
    pub fn finished_undos(&self) -> Vec<u32> {
        let undo = |item: &Finished| if let Finished::Job(ended) = item { ended.undo } else { None };
        self.finished.locked().rows().filter_map(undo).collect()
    }
}

#[cfg(test)]
mod tests;
