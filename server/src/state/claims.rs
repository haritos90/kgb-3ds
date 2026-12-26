//! Upload paths held by one writer or paused upload.

use std::net::{IpAddr, Shutdown, TcpStream};
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};

mod parts;
mod store;

use super::{JobEnd, Note, State};
use crate::failure::Failure;
use crate::lock::{CondvarExt, LockExt};
use crate::period::{UPLOAD_TAKEOVER_POLL, UPLOAD_TAKEOVER_TIMEOUT};
use crate::platform::Fs;
pub(super) use parts::PartList;
pub(super) use store::Claims;
use store::{HeldPart, MAX_HELD_PARTS, Picked, Writer, can_takeover, edit_part, overlaps, pick_held, upload_part};

/// Prefix for package install claims; no card path starts so.
const INSTALL_PREFIX: &str = "install/";

/// Claim key for a package install upload.
pub fn install_claim_key(name: &str) -> String {
    format!("{INSTALL_PREFIX}{name}")
}

/// Identifies one resumable upload across its ranges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UploadTag {
    /// Sent by the client; required on every follow-up.
    Chosen(String),
    /// Issued by the server; optional for the same peer.
    Issued(String),
}

impl UploadTag {
    pub fn as_str(&self) -> &str {
        match self {
            UploadTag::Chosen(value) | UploadTag::Issued(value) => value,
        }
    }
}

/// How a request asks to claim an upload path.
#[derive(Clone, Copy)]
pub enum UploadAsk<'a> {
    /// Whole file, or a ranged upload starting at byte 0.
    Start { peer: IpAddr, token: Option<&'a str>, is_ranged: bool },
    /// A later range continuing a paused upload.
    Resume { peer: IpAddr, total: u64, token: Option<&'a str> },
    /// Asking for the bytes held, to go on from there.
    Probe { peer: IpAddr, token: Option<&'a str>, size: Option<u64> },
    /// Dropping a held upload part.
    Delete { peer: IpAddr, token: Option<&'a str> },
}

impl UploadAsk<'_> {
    fn conflict(&self) -> Failure {
        match self {
            UploadAsk::Start { .. } | UploadAsk::Resume { .. } => Failure::UploadInProgress,
            UploadAsk::Probe { .. } | UploadAsk::Delete { .. } => Failure::UploadRunning,
        }
    }

    fn peer(&self) -> IpAddr {
        match self {
            UploadAsk::Start { peer, .. }
            | UploadAsk::Resume { peer, .. }
            | UploadAsk::Probe { peer, .. }
            | UploadAsk::Delete { peer, .. } => *peer,
        }
    }

    fn is_ranged(&self) -> bool {
        matches!(self, UploadAsk::Start { is_ranged: true, .. } | UploadAsk::Resume { .. })
    }
}

/// Holds an upload path; released on drop.
pub struct UploadClaim {
    state: Arc<State>,
    path: String,
}

impl UploadClaim {
    /// Reserves the path while this ranged upload waits paused.
    #[optimize(size)]
    pub fn hold_part(&self, total: u64, peer: IpAddr, tag: UploadTag, file: Option<String>) -> u64 {
        let (lease, evicted, wake) = {
            let mut claims = self.state.claims.locked();
            claims.clear_abandoned(&self.path, file.as_deref());
            claims.parts.retain(|part| part.path != self.path);
            let (evicted, wake) = if claims.parts.len() >= MAX_HELD_PARTS {
                claims.evict_oldest_idle().map_or((None, false), |(id, added)| (Some(id), added))
            } else {
                (None, false)
            };
            let lease = claims.next_lease();
            claims.parts.push(HeldPart {
                id: lease,
                path: self.path.clone(),
                total,
                peer,
                tag,
                file,
                since: Instant::now(),
            });
            (lease, evicted, wake)
        };
        if let Some(id) = evicted {
            self.state.end_held_lease(id, &JobEnd::Failed(Failure::UploadInterrupted.into()));
        }
        if wake {
            self.state.wake_reaper();
        }
        lease
    }

    /// Releases any held reservation for this upload's path.
    pub fn release_part(&self) {
        let mut claims = self.state.claims.locked();
        claims.parts.retain(|part| part.path != self.path);
        claims.clear_abandoned(&self.path, None);
    }
}

impl Drop for UploadClaim {
    fn drop(&mut self) {
        let ended;
        {
            let mut claims = self.state.claims.locked();
            let ours = claims.writers.iter().position(|w| w.path == self.path);
            ended = ours.map(|at| claims.writers.remove(at));
            let now = Instant::now();
            if let Some(part) = claims.parts.iter_mut().find(|part| part.path == self.path) {
                part.since = now;
            }
        }
        self.state.released.notify_all();
        // Its stream may close here, which may take long.
        drop(ended);
    }
}

/// An active claim together with its upload identity and state.
pub struct Claimed {
    pub claim: UploadClaim,
    /// Tag of this upload, when ranged or matched to held.
    pub tag: Option<UploadTag>,
    /// Lease ID matched from an existing held part.
    pub lease: Option<u64>,
    /// True when a start replaces its own paused upload.
    pub is_restart: bool,
    /// True when a resume, probe or delete matched held.
    pub has_held: bool,
    /// Abandoned part files on this path to delete first.
    pub expired_files: Vec<String>,
}

impl State {
    /// Reserves an upload path; `is_takeover` ends a stalled holder first.
    #[optimize(size)]
    pub fn claim(
        self: &Arc<Self>,
        path: &str,
        stream: Option<Arc<TcpStream>>,
        is_takeover: bool,
    ) -> Option<UploadClaim> {
        self.claim_within(path, stream, is_takeover.then_some(UPLOAD_TAKEOVER_TIMEOUT))
    }

    /// Cuts a stalled writer, then waits a little for `path`.
    fn end_writer(&self, stream: Option<Arc<TcpStream>>, path: &str) -> MutexGuard<'_, Claims> {
        // It may take long; the screen thread wants the lock.
        if let Some(stream) = stream {
            let _ = stream.shutdown(Shutdown::Both);
        }
        let is_written = |claims: &mut Claims| claims.writers.iter().any(|w| overlaps(&w.path, path));
        self.released.wait_timeout_while_locked(self.claims.locked(), UPLOAD_TAKEOVER_POLL, is_written)
    }

    /// As `claim`; a takeover waits at most its limit.
    #[optimize(size)]
    fn claim_within(
        self: &Arc<Self>,
        path: &str,
        stream: Option<Arc<TcpStream>>,
        takeover: Option<Duration>,
    ) -> Option<UploadClaim> {
        let (now, is_takeover) = (Instant::now(), takeover.is_some());
        self.end_stale_held(now);
        let deadline = now + takeover.unwrap_or_default();
        let spare = edit_part(path);
        let mut claims = self.claims.locked();
        let mut wake = claims.purge_expired(now);
        // Folded wider than any card folds: one file, one claim.
        while let Some(w) = claims.writers.iter().find(|w| overlaps(&w.path, path)) {
            // Only the exact path's stream may be taken over.
            if !is_takeover || w.path != path || w.stream.is_none() || Instant::now() >= deadline {
                drop(claims);
                if wake {
                    self.wake_reaper();
                }
                return None;
            }
            let stream = w.stream.clone();
            drop(claims);
            claims = self.end_writer(stream, path);
            wake |= claims.purge_expired(Instant::now());
        }
        let blocked =
            claims.conflicts_other(path, spare.as_deref()) || (!is_takeover && claims.find_part(path).is_some());
        if blocked {
            drop(claims);
            if wake {
                self.wake_reaper();
            }
            return None;
        }
        claims.writers.push(Writer { path: path.into(), part: spare, stream, is_ranged: false, peer: None, tag: None });
        drop(claims);
        if wake {
            self.wake_reaper();
        }
        Some(UploadClaim { state: self.clone(), path: path.into() })
    }

    /// Reserves `path` for an upload, resume, probe or delete.
    #[optimize(size)]
    pub fn claim_upload(
        self: &Arc<Self>,
        path: &str,
        stream: Option<Arc<TcpStream>>,
        ask: UploadAsk<'_>,
        issue: impl FnOnce() -> String,
    ) -> Result<Claimed, Failure> {
        let now = Instant::now();
        self.end_stale_held(now);
        let deadline = now + UPLOAD_TAKEOVER_TIMEOUT;
        let spare = upload_part(path);
        let mut claims = self.claims.locked();
        let mut wake = claims.purge_expired(now);
        while let Some(w) = claims.writers.iter().find(|w| overlaps(&w.path, path)) {
            if !can_takeover(w, path, &ask) || Instant::now() >= deadline {
                drop(claims);
                if wake {
                    self.wake_reaper();
                }
                return Err(ask.conflict());
            }
            let stream = w.stream.clone();
            drop(claims);
            claims = self.end_writer(stream, path);
            wake |= claims.purge_expired(Instant::now());
        }
        if claims.conflicts_other(path, spare.as_deref()) {
            drop(claims);
            if wake {
                self.wake_reaper();
            }
            return Err(ask.conflict());
        }
        let now = Instant::now();
        let found = claims.find_part(path);
        let Picked { tag, lease, is_restart, has_held, touched } =
            match pick_held(&mut claims, path, ask, found, now, issue) {
                Ok(picked) => picked,
                Err(failure) => {
                    drop(claims);
                    if wake {
                        self.wake_reaper();
                    }
                    return Err(failure);
                }
            };
        let expired_files = claims.drain_abandoned(path);
        claims.writers.push(Writer {
            path: path.into(),
            part: spare,
            stream,
            is_ranged: ask.is_ranged(),
            peer: Some(ask.peer()),
            tag: tag.clone(),
        });
        drop(claims);
        if wake {
            self.wake_reaper();
        }
        if touched {
            self.touch_held(path, now);
        }
        Ok(Claimed {
            claim: UploadClaim { state: self.clone(), path: path.into() },
            tag,
            lease,
            is_restart,
            has_held,
            expired_files,
        })
    }

    /// The tag of the upload paused on `path`; changes nothing.
    #[optimize(size)]
    pub fn paused_tag(
        &self,
        path: &str,
        peer: IpAddr,
        token: Option<&str>,
        size: Option<u64>,
    ) -> Result<Option<UploadTag>, Failure> {
        let claims = self.claims.locked();
        let is_written = claims.writers.iter().any(|writer| overlaps(&writer.path, path));
        if is_written || claims.conflicts_other(path, upload_part(path).as_deref()) {
            return Err(Failure::UploadRunning);
        }
        let Some(at) = claims.find_part(path) else { return Ok(None) };
        let held = &claims.parts[at];
        held.answers(path, peer, token, size)?;
        Ok(Some(held.tag.clone()))
    }

    /// Whether an active or paused upload touches `path`.
    pub fn is_uploading_within(&self, path: &str) -> bool {
        let (uploading, wake) = {
            let mut claims = self.claims.locked();
            let wake = claims.purge_expired(Instant::now());
            (claims.is_uploading_within(path), wake)
        };
        if wake {
            self.wake_reaper();
        }
        uploading
    }

    /// Whether a held upload or active part file touches `path`.
    pub fn has_part_within(&self, path: &str) -> bool {
        let (has, wake) = {
            let mut claims = self.claims.locked();
            let wake = claims.purge_expired(Instant::now());
            (claims.has_part_within(path), wake)
        };
        if wake {
            self.wake_reaper();
        }
        has
    }

    pub(super) fn has_active_writer(&self, path: &str) -> bool {
        self.claims.locked().has_active_writer(path)
    }

    /// Whether a paused upload holds the exact `path`.
    pub(super) fn has_held_part(&self, path: &str) -> bool {
        let (has, wake) = {
            let mut claims = self.claims.locked();
            let wake = claims.purge_expired(Instant::now());
            (claims.parts.iter().any(|part| part.path == path), wake)
        };
        if wake {
            self.wake_reaper();
        }
        has
    }

    /// Whether a paused upload holds any spelling of `path`.
    pub(super) fn has_held_part_same(&self, path: &str) -> bool {
        let (has, wake) = {
            let mut claims = self.claims.locked();
            let wake = claims.purge_expired(Instant::now());
            (claims.find_part(path).is_some(), wake)
        };
        if wake {
            self.wake_reaper();
        }
        has
    }

    /// Releases a held reservation only if it still carries `lease`.
    pub fn release_part_lease(&self, path: &str, lease: u64) {
        self.claims.locked().parts.retain(|part| !(part.path == path && part.id == lease));
    }

    /// Drops a cancelled or expired held part and queues removal.
    pub(super) fn abandon_part(&self, path: &str, lease: Option<u64>) {
        let wake = {
            let mut claims = self.claims.locked();
            if claims.has_ranged_writer(path) {
                return;
            }
            let matches = |part: &HeldPart| part.path == path && lease.is_none_or(|id| part.id == id);
            if let Some(at) = claims.parts.iter().position(matches) {
                let part = claims.parts.remove(at);
                part.file.is_some_and(|file| claims.push_abandoned(part.path, file))
            } else {
                false
            }
        };
        if wake {
            self.wake_reaper();
        }
    }

    /// Drops idle file-backed held parts and queues their removal.
    #[optimize(size)]
    pub fn abandon_idle_parts(&self) {
        let wake = {
            let mut claims = self.claims.locked();
            let mut added = false;
            let mut kept = Vec::with_capacity(claims.parts.len());
            for part in std::mem::take(&mut claims.parts) {
                if part.file.is_some() && !claims.has_active_writer(&part.path) {
                    if let Some(file) = part.file {
                        added |= claims.push_abandoned(part.path, file);
                    }
                } else {
                    kept.push(part);
                }
            }
            claims.parts = kept;
            added
        };
        if wake {
            self.wake_reaper();
        }
    }

    /// Whether abandoned part files wait to be removed.
    pub fn has_abandoned_parts(&self) -> bool {
        !self.claims.locked().abandoned.is_empty()
    }

    /// Purges expired held parts and reports idle abandoned files.
    pub fn has_idle_abandoned(&self) -> bool {
        let mut claims = self.claims.locked();
        claims.purge_expired(Instant::now());
        claims.abandoned.iter().any(|item| !claims.is_busy(&item.path))
    }

    /// Claims each idle abandoned part file for safe removal.
    #[optimize(size)]
    pub fn take_abandoned_parts(self: &Arc<Self>) -> Vec<(UploadClaim, String)> {
        let mut claims = self.claims.locked();
        claims.purge_expired(Instant::now());
        let mut ready = Vec::new();
        let mut kept = Vec::new();
        let abandoned = std::mem::take(&mut claims.abandoned);
        for item in abandoned {
            if claims.is_busy(&item.path) {
                kept.push(item);
            } else {
                let spare = upload_part(&item.path);
                claims.writers.push(Writer {
                    path: item.path.clone(),
                    part: spare,
                    stream: None,
                    is_ranged: false,
                    peer: None,
                    tag: None,
                });
                ready.push((UploadClaim { state: self.clone(), path: item.path }, item.file));
            }
        }
        claims.abandoned = kept;
        ready
    }

    /// Removes idle abandoned part files under per-path claims.
    #[optimize(size)]
    pub fn reap_abandoned(self: &Arc<Self>, sd: &dyn Fs) {
        for (claim, file) in self.take_abandoned_parts() {
            self.log_err(claim.drop_part(sd, sd, &file), |cause| Note::remove_failed(&file, cause));
        }
    }
}

#[cfg(test)]
mod tests;
