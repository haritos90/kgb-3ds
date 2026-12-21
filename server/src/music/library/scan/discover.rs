//! Phase 1 shallow directory walk and folder stats collection.

use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::thread;
use std::time::Instant;

use super::{AUDIO_YIELD_EVERY, ScanBounds, ScanControl};
use crate::browse::{DirStats, DirStatsCache};
use crate::card::FOLDER_ENTRIES_MAX;
use crate::music::folder::cmp_natural;
use crate::music::library::ScanPhase;
use crate::music::{Codec, Kind};
use crate::paths::join;
use crate::period::{LIBRARY_AUDIO_YIELD, LIBRARY_DISCOVER_PACE};
use crate::platform::{Entry, Fs};

/// Result of listing one folder during Phase 1 discovery.
struct FolderListed {
    folders: Vec<String>,
    files: Vec<Entry>,
    direct_items: usize,
    is_capped: bool,
    hit_depth: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WalkStage {
    Pending,
    Listed,
    Failed,
}

/// One folder frame on the Phase 1 post-order walk stack.
struct WalkFrame {
    path: String,
    depth: usize,
    children: Vec<String>,
    direct_songs: usize,
    direct_items: usize,
    subtotal_songs: usize,
    is_capped: bool,
    hit_depth: bool,
    stage: WalkStage,
}

impl WalkFrame {
    fn new(path: String, depth: usize) -> WalkFrame {
        WalkFrame {
            path,
            depth,
            children: Vec::new(),
            direct_songs: 0,
            direct_items: 0,
            subtotal_songs: 0,
            is_capped: false,
            hit_depth: false,
            stage: WalkStage::Pending,
        }
    }
}

/// Discovered audio files and truncation state from Phase 1.
pub(super) struct Discovered {
    pub(super) files: Vec<(String, Entry, Codec)>,
    pub(super) is_capped: bool,
    pub(super) is_cancelled: bool,
    pub(super) any_failed: bool,
}

fn list_folder(fs: &dyn Fs, path: &str, depth: usize, bounds: ScanBounds, cancel: &AtomicBool) -> Option<FolderListed> {
    let (mut folders, mut files, mut direct_items, mut is_capped, mut hit_depth) =
        (Vec::new(), Vec::new(), 0usize, false, false);
    let listed = fs.list(path, &mut |entry| {
        if cancel.load(AtomicOrdering::Relaxed) {
            return false;
        }
        if direct_items < bounds.folder_entries {
            direct_items += 1;
        }
        if entry.is_concealed() {
            return true;
        }
        if entry.is_folder {
            if depth <= 1 {
                is_capped = true;
                hit_depth = true;
                return true;
            }
            if folders.len() + files.len() >= bounds.folder_entries {
                is_capped = true;
                return false;
            }
            folders.push(entry.name);
        } else if matches!(Kind::of(&entry.name), Kind::Plays(_)) {
            if folders.len() + files.len() >= bounds.folder_entries {
                is_capped = true;
                return false;
            }
            files.push(entry);
        }
        true
    });
    listed.ok().map(|()| FolderListed { folders, files, direct_items, is_capped, hit_depth })
}

/// Records listed directory contents onto `frame` and `files`.
fn apply_listed(
    frame: &mut WalkFrame,
    mut listed: FolderListed,
    files: &mut Vec<(String, Entry, Codec)>,
    visited: usize,
    bounds: ScanBounds,
) -> bool {
    let mut is_capped = listed.is_capped;
    let direct_songs = listed.files.len();
    let mut frame_capped = listed.is_capped;
    for entry in listed.files {
        if files.len() >= bounds.tracks {
            is_capped = true;
            frame_capped = true;
            break;
        }
        let Kind::Plays(codec) = Kind::of(&entry.name) else { continue };
        files.push((join(&frame.path, &entry.name), entry, codec));
    }
    let mut children = Vec::new();
    if frame.depth > 1 {
        listed.folders.sort_by(|left, right| cmp_natural(left, right).then_with(|| left.cmp(right)));
        let budget = bounds.dirs.saturating_sub(visited);
        if listed.folders.len() > budget {
            is_capped = true;
            frame_capped = true;
        }
        children = listed.folders.into_iter().take(budget).rev().map(|name| join(&frame.path, &name)).collect();
    }
    frame.children = children;
    frame.direct_items = listed.direct_items;
    frame.direct_songs = direct_songs;
    frame.subtotal_songs = direct_songs;
    frame.is_capped = frame_capped;
    frame.hit_depth = listed.hit_depth;
    frame.stage = WalkStage::Listed;
    is_capped
}

/// Finishes one completed directory frame and caches its stats.
fn finish_frame(
    finished: WalkFrame,
    parent: Option<&mut WalkFrame>,
    dirs: Option<&DirStatsCache>,
    dirs_epoch: u64,
    bounds: ScanBounds,
) {
    let failed = finished.stage == WalkStage::Failed;
    let frame_capped = finished.is_capped || finished.subtotal_songs > bounds.folder_entries;
    if !failed
        && !frame_capped
        && !finished.hit_depth
        && let Some(dirs) = dirs
    {
        let stats = DirStats {
            direct_songs: finished.direct_songs.min(FOLDER_ENTRIES_MAX),
            recursive_songs: finished.subtotal_songs.min(FOLDER_ENTRIES_MAX),
            direct_items: finished.direct_items.min(FOLDER_ENTRIES_MAX),
            is_capped: false,
            is_complete: true,
            is_dirty: false,
        };
        dirs.put_walked(finished.path, stats, dirs_epoch);
    }
    if let Some(parent) = parent {
        parent.subtotal_songs = parent.subtotal_songs.saturating_add(finished.subtotal_songs);
        parent.is_capped |= frame_capped;
        parent.hit_depth |= finished.hit_depth;
        if failed {
            parent.stage = WalkStage::Failed;
        }
    }
}

/// Phase 1: fast shallow walk collecting files and folder stats.
pub(super) fn discover(
    fs: &dyn Fs,
    root: &str,
    control: &ScanControl<'_>,
    bounds: ScanBounds,
    dirs_epoch: u64,
) -> Discovered {
    if let Some(progress) = control.progress {
        progress.set_phase(ScanPhase::Discovering);
    }
    let mut files = Vec::new();
    let (mut visited, mut folders_since_notify, mut is_capped, mut any_failed) = (0usize, 0usize, false, false);
    let mut last_notify = Instant::now();
    let mut stack = vec![WalkFrame::new(root.to_string(), bounds.depth)];

    while !stack.is_empty() {
        if control.is_cancelled() {
            return Discovered { files, is_capped, is_cancelled: true, any_failed };
        }
        let needs_list = stack.last().is_some_and(|frame| frame.stage == WalkStage::Pending);
        if needs_list {
            if files.len() >= bounds.tracks || visited >= bounds.dirs {
                is_capped = true;
                break;
            }
            visited += 1;
            folders_since_notify += 1;
            if let Some(progress) = control.progress {
                progress.set_folders(visited);
            }
            if visited.is_multiple_of(AUDIO_YIELD_EVERY) && control.is_playing() {
                thread::sleep(LIBRARY_AUDIO_YIELD);
            }
            (control.give_way)();
            if control.is_cancelled() {
                return Discovered { files, is_capped, is_cancelled: true, any_failed };
            }
            let Some((path, depth)) = stack.last().map(|frame| (frame.path.clone(), frame.depth)) else { break };
            let Some(listed) = list_folder(fs, &path, depth, bounds, control.cancel) else {
                any_failed = true;
                if let Some(frame) = stack.last_mut() {
                    frame.stage = WalkStage::Failed;
                }
                continue;
            };
            if let Some(frame) = stack.last_mut() {
                is_capped |= apply_listed(frame, listed, &mut files, visited, bounds);
            }
            if let Some(progress) = control.progress {
                progress.set_discovered(files.len());
                if folders_since_notify >= bounds.discover_stride || last_notify.elapsed() >= LIBRARY_DISCOVER_PACE {
                    folders_since_notify = 0;
                    last_notify = Instant::now();
                    (control.on_progress)();
                }
            }
            continue;
        }
        let next_child = {
            let Some(frame) = stack.last_mut() else { break };
            if frame.stage == WalkStage::Listed {
                if !frame.children.is_empty() && (files.len() >= bounds.tracks || visited >= bounds.dirs) {
                    is_capped = true;
                    break;
                }
                frame.children.pop().map(|child| (child, frame.depth - 1))
            } else {
                None
            }
        };
        if let Some((child, depth)) = next_child {
            stack.push(WalkFrame::new(child, depth));
        } else if let Some(finished) = stack.pop() {
            finish_frame(finished, stack.last_mut(), control.dirs, dirs_epoch, bounds);
        }
    }
    Discovered { files, is_capped, is_cancelled: false, any_failed }
}
