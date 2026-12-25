//! Iterative cancellable progressive recursive directory tree counter.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::tree::{DirStats, DirStatsCache};
use super::yield_for_audio;
use crate::card::FOLDER_ENTRIES_MAX;
use crate::paths::join;
use crate::platform::Fs;

/// Deepest subfolder level walked when counting songs.
pub const COUNT_DEPTH_MAX: usize = 8;
/// Directories listed per bounded incremental tree step.
pub const TREE_STEP_DIRS: usize = 8;
/// Directories listed between yields while audio plays.
const AUDIO_YIELD_EVERY: usize = 4;

/// Outcome of one incremental tree counting step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkProgress {
    /// Partial count gathered so far; walk continues.
    Tick { songs: usize, is_capped: bool },
    /// Walk finished cleanly with settled stats.
    Done(DirStats),
    /// Walk hit an I/O error; the old counts are dropped.
    Failed,
    /// Walk stopped early on cancel signal.
    Cancelled,
}

/// Listing status of one directory frame.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Pending,
    Listed,
    Failed,
}

/// One directory frame on the explicit post-order stack.
struct Frame {
    path: String,
    depth: usize,
    children: Vec<String>,
    direct_songs: usize,
    direct_items: usize,
    subtotal_songs: usize,
    is_capped: bool,
    hit_depth: bool,
    stage: Stage,
}

impl Frame {
    fn new(path: String, depth: usize) -> Frame {
        Frame {
            path,
            depth,
            children: Vec::new(),
            direct_songs: 0,
            direct_items: 0,
            subtotal_songs: 0,
            is_capped: false,
            hit_depth: false,
            stage: Stage::Pending,
        }
    }
}

/// Resumable iterative post-order recursive tree counter.
pub struct TreeWalk {
    root: String,
    stack: Vec<Frame>,
    total_songs: usize,
    visited_dirs: usize,
    is_capped: bool,
    epoch: u64,
    is_song: fn(&str) -> bool,
}

impl TreeWalk {
    /// Starts a fresh iterative recursive count for `root`.
    pub fn new(root: String, epoch: u64, is_song: fn(&str) -> bool) -> TreeWalk {
        let frame = Frame::new(root.clone(), COUNT_DEPTH_MAX);
        TreeWalk { root, stack: vec![frame], total_songs: 0, visited_dirs: 0, is_capped: false, epoch, is_song }
    }

    pub fn root(&self) -> &str {
        &self.root
    }

    /// Whether `dirs` still takes what this walk counts.
    pub fn is_current(&self, dirs: &DirStatsCache) -> bool {
        dirs.epoch() == self.epoch
    }

    /// Advances up to `TREE_STEP_DIRS` directories or `budget`.
    pub fn step(
        &mut self,
        fs: &dyn Fs,
        dirs: &DirStatsCache,
        cancel: &AtomicBool,
        audio_active: Option<&AtomicBool>,
        give_way: &dyn Fn() -> bool,
        budget: Duration,
    ) -> WalkProgress {
        let started = Instant::now();
        let mut stepped = 0usize;
        while !self.stack.is_empty() {
            if cancel.load(Ordering::Relaxed) {
                return WalkProgress::Cancelled;
            }
            if stepped >= TREE_STEP_DIRS || (stepped > 0 && started.elapsed() >= budget) {
                return WalkProgress::Tick {
                    songs: self.total_songs.min(FOLDER_ENTRIES_MAX),
                    is_capped: self.is_capped,
                };
            }
            let needs_list = self.stack.last().is_some_and(|frame| frame.stage == Stage::Pending);
            if needs_list {
                if let Some(stats) = self.reuse_checked(dirs) {
                    if self.stack.is_empty() {
                        return WalkProgress::Done(stats);
                    }
                    continue;
                }
                if give_way() || cancel.load(Ordering::Relaxed) {
                    return WalkProgress::Cancelled;
                }
                stepped += 1;
                if self.list_top(fs, cancel) {
                    return WalkProgress::Cancelled;
                }
                if stepped.is_multiple_of(AUDIO_YIELD_EVERY) && !cancel.load(Ordering::Relaxed) {
                    yield_for_audio(audio_active);
                }
            } else if let Some(done) = self.advance_top(dirs) {
                return done;
            }
        }
        WalkProgress::Failed
    }

    /// Folds a subtree counted on the card since the start.
    fn reuse_checked(&mut self, dirs: &DirStatsCache) -> Option<DirStats> {
        let kept = dirs.kept(&self.stack.last()?.path)?;
        if kept.needs_walk || !kept.stats.is_complete {
            return None;
        }
        let cached = kept.stats;
        let finished = self.stack.pop()?;
        let added = self.total_songs.saturating_add(cached.recursive_songs);
        let hit_cap = added >= FOLDER_ENTRIES_MAX || cached.is_capped;
        self.total_songs = added.min(FOLDER_ENTRIES_MAX);
        self.is_capped |= hit_cap;
        if let Some(parent) = self.stack.last_mut() {
            parent.subtotal_songs = parent.subtotal_songs.saturating_add(cached.recursive_songs);
            parent.is_capped |= cached.is_capped || hit_cap;
            parent.hit_depth |= finished.hit_depth;
        }
        Some(cached)
    }

    /// Lists top frame shallowly; returns true when cancelled.
    fn list_top(&mut self, fs: &dyn Fs, cancel: &AtomicBool) -> bool {
        let is_song = self.is_song;
        let is_root = self.stack.len() == 1;
        let Some(frame) = self.stack.last_mut() else { return false };
        if self.total_songs >= FOLDER_ENTRIES_MAX || self.visited_dirs >= FOLDER_ENTRIES_MAX {
            frame.is_capped = true;
            frame.stage = Stage::Listed;
            self.is_capped = true;
            return false;
        }
        self.visited_dirs += 1;
        let path = frame.path.clone();
        let depth = frame.depth;
        let mut direct_items = 0usize;
        let mut direct_songs = 0usize;
        let mut children = Vec::new();
        let mut hit_depth = false;
        let mut is_capped = false;
        let listed = fs.list(&path, &mut |entry| {
            if cancel.load(Ordering::Relaxed) {
                return false;
            }
            if direct_items < FOLDER_ENTRIES_MAX {
                direct_items += 1;
            }
            if entry.is_concealed() {
                return true;
            }
            if entry.is_folder {
                if depth > 1 {
                    if !is_capped && children.len() < FOLDER_ENTRIES_MAX {
                        children.push(join(&path, &entry.name));
                    } else {
                        is_capped = true;
                    }
                } else {
                    hit_depth = true;
                }
            } else if is_song(&entry.name) {
                if self.total_songs >= FOLDER_ENTRIES_MAX {
                    is_capped = true;
                    self.is_capped = true;
                    if !is_root {
                        return false;
                    }
                } else {
                    direct_songs += 1;
                    self.total_songs += 1;
                }
            }
            !(is_capped && direct_items >= FOLDER_ENTRIES_MAX)
        });
        if cancel.load(Ordering::Relaxed) {
            return true;
        }
        if listed.is_err() {
            frame.stage = Stage::Failed;
            return false;
        }
        children.reverse();
        frame.children = children;
        frame.direct_items = direct_items;
        frame.direct_songs = direct_songs;
        frame.subtotal_songs = direct_songs;
        frame.hit_depth = hit_depth;
        frame.is_capped = is_capped;
        self.is_capped |= is_capped;
        frame.stage = Stage::Listed;
        false
    }

    /// Pushes next child or completes and caches the top frame.
    fn advance_top(&mut self, dirs: &DirStatsCache) -> Option<WalkProgress> {
        let next_child = {
            let frame = self.stack.last_mut()?;
            if self.total_songs >= FOLDER_ENTRIES_MAX || self.visited_dirs >= FOLDER_ENTRIES_MAX {
                if !frame.children.is_empty() {
                    frame.is_capped = true;
                    self.is_capped = true;
                    frame.children.clear();
                }
                None
            } else {
                frame.children.pop().map(|child| (child, frame.depth - 1))
            }
        };
        if let Some((child, depth)) = next_child {
            self.stack.push(Frame::new(child, depth));
            return None;
        }
        let finished = self.stack.pop()?;
        let is_root = self.stack.is_empty();
        let is_capped = finished.is_capped || finished.subtotal_songs > FOLDER_ENTRIES_MAX;
        let stats = DirStats {
            direct_songs: finished.direct_songs.min(FOLDER_ENTRIES_MAX),
            recursive_songs: finished.subtotal_songs.min(FOLDER_ENTRIES_MAX),
            direct_items: finished.direct_items.min(FOLDER_ENTRIES_MAX),
            is_capped,
            is_complete: true,
            is_dirty: false,
        };
        let failed = finished.stage == Stage::Failed;
        if failed {
            dirs.forget_unread(&finished.path, self.epoch);
        } else if is_root || (!is_capped && !finished.hit_depth) {
            dirs.put_walked(finished.path, stats, self.epoch);
        }
        if let Some(parent) = self.stack.last_mut() {
            parent.subtotal_songs = parent.subtotal_songs.saturating_add(finished.subtotal_songs);
            parent.is_capped |= is_capped;
            parent.hit_depth |= finished.hit_depth;
            if failed {
                parent.stage = Stage::Failed;
            }
            return None;
        }
        if failed { Some(WalkProgress::Failed) } else { Some(WalkProgress::Done(stats)) }
    }
}

/// Runs a full iterative recursive count for `root`.
pub fn count_recursive(
    fs: &dyn Fs,
    root: &str,
    dirs: &DirStatsCache,
    is_song: fn(&str) -> bool,
    cancel: &AtomicBool,
    give_way: &dyn Fn() -> bool,
) -> WalkProgress {
    let mut walk = TreeWalk::new(root.to_string(), dirs.epoch(), is_song);
    loop {
        match walk.step(fs, dirs, cancel, None, give_way, Duration::MAX) {
            WalkProgress::Tick { .. } => {}
            done => return done,
        }
    }
}
