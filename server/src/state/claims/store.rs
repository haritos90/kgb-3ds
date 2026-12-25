//! Active writers, paused uploads and abandoned part files.

use std::net::{IpAddr, Shutdown, TcpStream};
use std::sync::Arc;
use std::time::Instant;

use super::{UploadAsk, UploadTag};
use crate::card::Wrap;
use crate::config::is_same_secret;
use crate::failure::Failure;
use crate::paths;
use crate::period::HELD_UPLOAD_GRACE;

/// Paused uploads kept in memory at once.
pub(super) const MAX_HELD_PARTS: usize = 64;

/// Active writers, paused uploads and stale parts, under one lock.
#[derive(Default)]
pub(in crate::state) struct Claims {
    next_lease: u64,
    pub(super) writers: Vec<Writer>,
    pub(super) parts: Vec<HeldPart>,
    /// Part files of expired or cancelled uploads to delete.
    pub(super) abandoned: Vec<Abandoned>,
}

/// An upload path, and the connection writing it.
pub(super) struct Writer {
    pub(super) path: String,
    /// Card part file paired with `path`, when any.
    pub(super) part: Option<String>,
    pub(super) stream: Option<Arc<TcpStream>>,
    pub(super) is_ranged: bool,
    pub(super) peer: Option<IpAddr>,
    pub(super) tag: Option<UploadTag>,
}

/// A paused upload's reservation on its path and part file.
#[derive(Clone, Debug)]
pub(super) struct HeldPart {
    pub(super) id: u64,
    pub(super) path: String,
    pub(super) total: u64,
    pub(super) peer: IpAddr,
    pub(super) tag: UploadTag,
    /// Part file on disk, deleted on expiry or cancel.
    pub(super) file: Option<String>,
    pub(super) since: Instant,
}

/// A stale part file waiting to be deleted under claim.
pub(super) struct Abandoned {
    pub(super) path: String,
    pub(super) file: String,
}

/// Upload part path on a storage.
pub(super) fn upload_part(path: &str) -> Option<String> {
    (path.starts_with('/') && path != "/").then(|| Wrap::Upload.around(path))
}

/// Edit part path on a storage.
pub(super) fn edit_part(path: &str) -> Option<String> {
    (path.starts_with('/') && path != "/").then(|| Wrap::Part.around(path))
}

/// Constant-time token comparison.
pub(super) fn is_same_token(left: &str, right: &str) -> bool {
    is_same_secret(left.as_bytes(), right.as_bytes())
}

/// Whether either path lies inside the other.
fn is_nested(first: &str, second: &str) -> bool {
    let root_holds = |outer: &str, inner: &str| outer == "/" && inner.starts_with('/') && inner != "/";
    root_holds(first, second)
        || root_holds(second, first)
        || paths::is_inside(first, second)
        || paths::is_inside(second, first)
}

/// Whether `first` and `second` match or nest.
pub(super) fn overlaps(first: &str, second: &str) -> bool {
    paths::is_same(first, second) || is_nested(first, second)
}

/// Whether `ask` may end a stalled active writer on `path`.
#[optimize(size)]
pub(super) fn can_takeover(writer: &Writer, path: &str, ask: &UploadAsk<'_>) -> bool {
    if writer.path != path || !writer.is_ranged || writer.stream.is_none() {
        return false;
    }
    match (ask, &writer.tag) {
        (
            UploadAsk::Start { token: Some(token), is_ranged: true, .. }
            | UploadAsk::Resume { token: Some(token), .. }
            | UploadAsk::Probe { token: Some(token), .. }
            | UploadAsk::Delete { token: Some(token), .. },
            Some(tag),
        ) => is_same_token(tag.as_str(), token),
        (
            UploadAsk::Resume { peer, token: None, .. }
            | UploadAsk::Probe { peer, token: None, .. }
            | UploadAsk::Delete { peer, token: None },
            Some(UploadTag::Issued(_)),
        ) => writer.peer == Some(*peer),
        _ => false,
    }
}

/// Whether `token` and `peer` match `held`.
pub(super) fn matches_sender(held: &HeldPart, peer: IpAddr, token: Option<&str>) -> bool {
    match (token, &held.tag) {
        (Some(value), tag) => is_same_token(value, tag.as_str()),
        (None, UploadTag::Issued(_)) => held.peer == peer,
        (None, UploadTag::Chosen(_)) => false,
    }
}

impl HeldPart {
    /// Refuses a question about it from anyone but its sender.
    #[optimize(size)]
    pub(super) fn answers(
        &self,
        path: &str,
        peer: IpAddr,
        token: Option<&str>,
        size: Option<u64>,
    ) -> Result<(), Failure> {
        if self.path != path || !matches_sender(self, peer, token) {
            return Err(Failure::UploadRunning);
        }
        if size.is_some_and(|expected| expected != self.total) {
            return Err(Failure::ResumeMismatch);
        }
        Ok(())
    }
}

/// Ends a stalled writer's connection so its claim drops.
pub(super) fn end_writer(stream: Option<&Arc<TcpStream>>) {
    if let Some(stream) = stream {
        let _ = stream.shutdown(Shutdown::Both);
    }
}

impl Claims {
    pub(super) fn next_lease(&mut self) -> u64 {
        self.next_lease += 1;
        self.next_lease
    }

    pub(super) fn has_active_writer(&self, path: &str) -> bool {
        self.writers.iter().any(|w| paths::is_same(&w.path, path))
    }

    pub(super) fn has_ranged_writer(&self, path: &str) -> bool {
        self.writers.iter().any(|w| w.is_ranged && paths::is_same(&w.path, path))
    }

    /// Drops expired idle held parts and queues their files.
    #[optimize(size)]
    pub(super) fn purge_expired(&mut self, now: Instant) -> bool {
        let mut added = false;
        let mut kept = Vec::with_capacity(self.parts.len());
        for part in std::mem::take(&mut self.parts) {
            if now >= part.since + HELD_UPLOAD_GRACE && !self.has_active_writer(&part.path) {
                if let Some(file) = part.file {
                    added |= self.push_abandoned(part.path, file);
                }
            } else {
                kept.push(part);
            }
        }
        self.parts = kept;
        added
    }

    /// Evicts the oldest idle file-backed held part when full.
    pub(super) fn evict_oldest_idle(&mut self) -> Option<(u64, bool)> {
        let at = self
            .parts
            .iter()
            .enumerate()
            .filter(|(_, part)| part.file.is_some() && !self.has_active_writer(&part.path))
            .min_by_key(|(_, part)| part.since)
            .map(|(at, _)| at)?;
        let part = self.parts.remove(at);
        let added = part.file.is_some_and(|file| self.push_abandoned(part.path, file));
        Some((part.id, added))
    }

    /// Queues a removal; none is forgotten before its file goes.
    pub(super) fn push_abandoned(&mut self, path: String, file: String) -> bool {
        if self.abandoned.iter().any(|item| item.file == file) {
            return false;
        }
        self.abandoned.push(Abandoned { path, file });
        true
    }

    /// Drops queued removals for a path or part file.
    pub(super) fn clear_abandoned(&mut self, path: &str, file: Option<&str>) {
        self.abandoned.retain(|item| {
            !paths::is_same(&item.path, path) && !file.is_some_and(|name| paths::is_same(&item.file, name))
        });
    }

    /// Files abandoned on any spelling matching `path`.
    pub(super) fn drain_abandoned(&mut self, path: &str) -> Vec<String> {
        let mut drained = Vec::new();
        let mut kept = Vec::with_capacity(self.abandoned.len());
        for item in self.abandoned.drain(..) {
            if paths::is_same(&item.path, path) {
                drained.push(item.file);
            } else {
                kept.push(item);
            }
        }
        self.abandoned = kept;
        drained
    }

    pub(super) fn find_part(&self, path: &str) -> Option<usize> {
        self.parts.iter().position(|part| paths::is_same(&part.path, path))
    }

    pub(super) fn is_busy(&self, path: &str) -> bool {
        self.has_active_writer(path) || self.find_part(path).is_some()
    }

    /// Whether `path` or its `spare` clashes with another upload.
    pub(super) fn conflicts_other(&self, path: &str, spare: Option<&str>) -> bool {
        let clashes = |other: &str, file: Option<&str>| {
            if paths::is_same(other, path) {
                return false;
            }
            is_nested(other, path)
                || file.is_some_and(|file| overlaps(file, path))
                || spare.is_some_and(|mine| {
                    paths::is_same(other, mine) || file.is_some_and(|held| paths::is_same(held, mine))
                })
        };
        self.writers.iter().any(|writer| clashes(&writer.path, writer.part.as_deref()))
            || self.parts.iter().any(|part| clashes(&part.path, part.file.as_deref()))
    }

    /// Whether any active or paused upload touches `path`.
    pub(super) fn is_uploading_within(&self, path: &str) -> bool {
        let hits =
            |other: &str, file: Option<&str>| overlaps(other, path) || file.is_some_and(|file| overlaps(file, path));
        self.writers.iter().any(|writer| hits(&writer.path, writer.part.as_deref()))
            || self.parts.iter().any(|part| hits(&part.path, part.file.as_deref()))
    }

    /// Whether a held upload or active part file touches `path`.
    pub(super) fn has_part_within(&self, path: &str) -> bool {
        let hits =
            |other: &str, file: Option<&str>| overlaps(other, path) || file.is_some_and(|file| overlaps(file, path));
        self.writers.iter().any(|writer| writer.part.as_deref().is_some_and(|file| overlaps(file, path)))
            || self.parts.iter().any(|part| hits(&part.path, part.file.as_deref()))
    }
}

/// Outcome of matching `ask` against a held upload.
pub(super) struct Picked {
    pub(super) tag: Option<UploadTag>,
    pub(super) lease: Option<u64>,
    pub(super) is_restart: bool,
    pub(super) has_held: bool,
    pub(super) touched: bool,
}

/// Checks `ask` against any held part on `path`.
#[optimize(size)]
pub(super) fn pick_held(
    claims: &mut Claims,
    path: &str,
    ask: UploadAsk<'_>,
    found: Option<usize>,
    now: Instant,
    issue: impl FnOnce() -> String,
) -> Result<Picked, Failure> {
    match ask {
        UploadAsk::Start { token, is_ranged, .. } => {
            if let Some(at) = found {
                let held = &claims.parts[at];
                let Some(value) = token.filter(|value| is_same_token(value, held.tag.as_str())) else {
                    return Err(Failure::UploadInProgress);
                };
                if held.path != path {
                    return Err(Failure::UploadInProgress);
                }
                let lease = held.id;
                claims.parts.remove(at);
                let tag = is_ranged.then(|| UploadTag::Chosen(value.into()));
                Ok(Picked { tag, lease: Some(lease), is_restart: true, has_held: false, touched: false })
            } else {
                let tag = is_ranged
                    .then(|| token.map_or_else(|| UploadTag::Issued(issue()), |value| UploadTag::Chosen(value.into())));
                Ok(Picked { tag, lease: None, is_restart: false, has_held: false, touched: false })
            }
        }
        UploadAsk::Resume { peer, total, token } => {
            let Some(at) = found else { return Err(Failure::ResumeMismatch) };
            let held = &mut claims.parts[at];
            if held.path != path || !matches_sender(held, peer, token) {
                return Err(Failure::UploadInProgress);
            }
            if held.total != total {
                return Err(Failure::ResumeMismatch);
            }
            held.since = now;
            Ok(Picked {
                tag: Some(held.tag.clone()),
                lease: Some(held.id),
                is_restart: false,
                has_held: true,
                touched: true,
            })
        }
        UploadAsk::Probe { peer, token, size } => {
            let Some(at) = found else {
                return Ok(Picked { tag: None, lease: None, is_restart: false, has_held: false, touched: false });
            };
            let held = &mut claims.parts[at];
            held.answers(path, peer, token, size)?;
            held.since = now;
            Ok(Picked {
                tag: Some(held.tag.clone()),
                lease: Some(held.id),
                is_restart: false,
                has_held: true,
                touched: true,
            })
        }
        UploadAsk::Delete { peer, token } => {
            let Some(at) = found else {
                return Ok(Picked { tag: None, lease: None, is_restart: false, has_held: false, touched: false });
            };
            let held = &claims.parts[at];
            held.answers(path, peer, token, None)?;
            Ok(Picked {
                tag: Some(held.tag.clone()),
                lease: Some(held.id),
                is_restart: false,
                has_held: true,
                touched: false,
            })
        }
    }
}
