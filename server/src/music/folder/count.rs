//! Iterative recursive song counter for synchronous folder reads.

use super::super::cache::{Cache, FolderCount};
use super::{COUNT_DEPTH_MAX, is_playable_name};
use crate::card::FOLDER_ENTRIES_MAX;
use crate::paths::join;
use crate::platform::Fs;

/// Shared budget across one recursive subfolder count walk.
struct CountWalk<'a> {
    songs: usize,
    visited: usize,
    cache: Option<&'a Cache>,
    epoch: Option<u64>,
}

/// Result of counting one subtree during a recursive walk.
struct Walked {
    songs: usize,
    is_capped: bool,
    hit_depth: bool,
    failed: bool,
}

/// Result of counting a subfolder, cached or walked.
pub(super) struct Counted {
    pub count: FolderCount,
    pub failed: bool,
}

/// Playable songs inside `path`, cached or walked.
pub(super) fn count_songs(
    fs: &dyn Fs,
    path: &str,
    modified: u64,
    cache: Option<&Cache>,
    give_way: &dyn Fn(),
) -> Counted {
    if let Some(count) = cache.and_then(|cache| cache.find_folder_count(path, modified)) {
        return Counted { count, failed: false };
    }
    let epoch = cache.map(Cache::epoch);
    let mut walk = CountWalk { songs: 0, visited: 0, cache, epoch };
    let walked = count_in(fs, path, modified, COUNT_DEPTH_MAX, &mut walk, give_way);
    Counted {
        count: FolderCount { songs: walked.songs.min(FOLDER_ENTRIES_MAX), is_capped: walked.is_capped },
        failed: walked.failed,
    }
}

/// Listing stage for one iterative count stack frame.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CountStage {
    Pending,
    Listed,
    Failed,
}

/// One directory frame on the explicit recursive count stack.
struct CountFrame {
    path: String,
    modified: u64,
    depth: usize,
    children: Vec<(String, u64)>,
    total: usize,
    is_capped: bool,
    hit_depth: bool,
    stage: CountStage,
}

impl CountFrame {
    fn new(path: String, modified: u64, depth: usize) -> CountFrame {
        CountFrame {
            path,
            modified,
            depth,
            children: Vec::new(),
            total: 0,
            is_capped: false,
            hit_depth: false,
            stage: CountStage::Pending,
        }
    }
}

/// Iterative post-order recursive song count for `path`.
fn count_in(
    fs: &dyn Fs,
    path: &str,
    modified: u64,
    depth: usize,
    walk: &mut CountWalk<'_>,
    give_way: &dyn Fn(),
) -> Walked {
    let mut stack = vec![CountFrame::new(path.to_string(), modified, depth)];
    while let Some(mut frame) = stack.pop() {
        if frame.stage == CountStage::Pending {
            if walk.songs >= FOLDER_ENTRIES_MAX || walk.visited >= FOLDER_ENTRIES_MAX {
                frame.is_capped = true;
                frame.stage = CountStage::Listed;
            } else {
                walk.visited += 1;
                give_way();
                let mut nested = Vec::new();
                let mut direct_songs = 0usize;
                let mut hit_depth = false;
                let mut is_capped = false;
                let listed = fs.list(&frame.path, &mut |entry| {
                    if entry.is_concealed() {
                        return true;
                    }
                    if entry.is_folder {
                        if frame.depth > 1 {
                            if nested.len() < FOLDER_ENTRIES_MAX {
                                nested.push((entry.name, entry.mtime.unwrap_or(0)));
                            } else {
                                is_capped = true;
                            }
                        } else {
                            hit_depth = true;
                        }
                    } else if is_playable_name(&entry.name) {
                        if walk.songs >= FOLDER_ENTRIES_MAX {
                            is_capped = true;
                            return false;
                        }
                        direct_songs += 1;
                        walk.songs += 1;
                    }
                    true
                });
                if listed.is_err() {
                    frame.stage = CountStage::Failed;
                } else {
                    nested.reverse();
                    frame.children = nested;
                    frame.total = direct_songs;
                    frame.hit_depth = hit_depth;
                    frame.is_capped = is_capped;
                    frame.stage = CountStage::Listed;
                }
            }
            stack.push(frame);
            continue;
        }
        if frame.stage == CountStage::Listed
            && let Some((name, child_modified)) = frame.children.pop()
        {
            if walk.songs >= FOLDER_ENTRIES_MAX || walk.visited >= FOLDER_ENTRIES_MAX {
                frame.is_capped = true;
                frame.children.clear();
                stack.push(frame);
            } else {
                let child_path = join(&frame.path, &name);
                let next_depth = frame.depth - 1;
                stack.push(frame);
                stack.push(CountFrame::new(child_path, child_modified, next_depth));
            }
            continue;
        }
        let failed = frame.stage == CountStage::Failed;
        if !failed
            && (frame.depth == COUNT_DEPTH_MAX || (!frame.is_capped && !frame.hit_depth))
            && let (Some(cache), Some(since)) = (walk.cache, walk.epoch)
        {
            let count = FolderCount { songs: frame.total.min(FOLDER_ENTRIES_MAX), is_capped: frame.is_capped };
            cache.put_folder_count_if_current(frame.path, frame.modified, count, since);
        }
        let walked = Walked { songs: frame.total, is_capped: frame.is_capped, hit_depth: frame.hit_depth, failed };
        if let Some(parent) = stack.last_mut() {
            parent.total = parent.total.saturating_add(walked.songs);
            parent.is_capped |= walked.is_capped;
            parent.hit_depth |= walked.hit_depth;
            if walked.failed {
                parent.stage = CountStage::Failed;
            }
        } else {
            return walked;
        }
    }
    Walked { songs: 0, is_capped: false, hit_depth: false, failed: true }
}
