//! Cross-platform Play later bookmarks sync and queue.

use std::collections::VecDeque;
use std::time::Instant;

use server::failure::Failure;
use server::state::Note;
use server::store::catalog::bookmarks;
use server::store::catalog::cache_fs::BOOKMARKS_FILE;
use server::store::catalog::{BookmarkKey, Bookmarks, MAX_BOOKMARKS, StorePlatform};
use server::toast::Toast;

use super::reading::{self, BookmarkOutcome};
use crate::app::App;
use crate::nav::lane::Lane;
use crate::period::RETRY_PAUSE;

/// Cross-platform bookmarks cache, turn tracker, and write queue.
#[derive(Default)]
pub struct BookmarkSync {
    set: Bookmarks,
    loaded: bool,
    turn: u32,
    lane: Lane<(u32, bool, BookmarkOutcome)>,
    queue: VecDeque<(BookmarkKey, bool)>,
    pause: Option<Instant>,
    told: bool,
}

impl BookmarkSync {
    pub fn set(&self) -> &Bookmarks {
        &self.set
    }

    pub fn is_bookmarked(&self, platform: StorePlatform, game_key: &str) -> bool {
        BookmarkKey::for_platform(platform, game_key).is_some_and(|key| self.set.contains(&key))
    }

    pub fn is_full(&self) -> bool {
        self.set.len() >= MAX_BOOKMARKS
    }

    pub fn until(&self, is_retro: bool) -> Option<Instant> {
        (is_retro || !self.queue.is_empty()).then_some(self.pause).flatten()
    }

    /// Applies a finished bookmark worker outcome.
    #[optimize(size)]
    fn apply(&mut self, app: &App, started_turn: u32, is_toggle: bool, outcome: BookmarkOutcome) -> bool {
        match outcome {
            BookmarkOutcome::Updated(updated, turn) => {
                self.set = updated;
                for (key, wanted) in &self.queue {
                    if !*wanted {
                        self.set.remove(key);
                    } else if self.set.add(key.clone()).is_err() {
                        // Keep replaying later queued removals when full.
                    }
                }
                self.loaded = true;
                self.turn = turn;
                self.pause = None;
                self.told = false;
                true
            }
            BookmarkOutcome::Full => {
                self.loaded = false;
                self.pause = None;
                app.refusals.because(Toast::NotChanged, Failure::PlayLaterFull);
                false
            }
            BookmarkOutcome::Failed(err) => {
                self.loaded = false;
                self.turn = started_turn;
                if !self.told {
                    app.state.log(Note::save_failed(BOOKMARKS_FILE, &err));
                    self.told = true;
                }
                if is_toggle {
                    app.refusals.because(Toast::NotChanged, err);
                }
                self.pause = Some(Instant::now() + RETRY_PAUSE);
                false
            }
        }
    }

    /// Drains finished bookmark work and starts the next.
    #[optimize(size)]
    pub fn follow(&mut self, app: &App, load_bookmarks: bool) -> bool {
        let changed = self
            .lane
            .take()
            .is_some_and(|(started_turn, is_toggle, outcome)| self.apply(app, started_turn, is_toggle, outcome));
        if !self.lane.is_free() {
            return changed;
        }
        let current_turn = bookmarks::turn();
        if current_turn != self.turn {
            self.pause = None;
        }
        if self.pause.is_some_and(|until| Instant::now() < until) {
            return changed;
        }
        self.pause = None;
        if let Some((key, wanted)) = self.queue.pop_front() {
            let (sd, retry) = (app.sd.clone(), key.clone());
            let job = move || (current_turn, true, reading::toggle_bookmark(sd.as_ref(), key, wanted));
            if !self.lane.start(app, job) {
                self.queue.push_front((retry, wanted));
                self.pause = Some(Instant::now() + RETRY_PAUSE);
            }
            return changed;
        }
        if load_bookmarks && (!self.loaded || self.turn != current_turn) {
            let sd = app.sd.clone();
            let job = move || (current_turn, false, reading::load_bookmarks(sd.as_ref()));
            if !self.lane.start(app, job) {
                self.pause = Some(Instant::now() + RETRY_PAUSE);
            }
        }
        changed
    }

    /// Queues a bookmark toggle for `game_key` on `platform`.
    #[optimize(size)]
    pub fn mark(&mut self, app: &App, platform: StorePlatform, game_key: &str) -> bool {
        let Some(key) = BookmarkKey::for_platform(platform, game_key) else { return false };
        let wanted = !self.set.contains(&key);
        if wanted && self.set.add(key.clone()).is_err() {
            app.refusals.because(Toast::NotChanged, Failure::PlayLaterFull);
            return false;
        }
        if !wanted {
            self.set.remove(&key);
        }
        self.pause = None;
        self.queue.push_back((key, wanted));
        true
    }

    /// Flushes queued bookmark toggles on shutdown.
    #[optimize(size)]
    pub fn keep(&mut self, app: &App) {
        if let Some((_, _, BookmarkOutcome::Updated(updated, _))) = self.lane.take() {
            self.set = updated;
        }
        reading::flush_bookmarks(app, std::mem::take(&mut self.queue));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::Ordering;

    use server::lock::LockExt;
    use server::store::catalog::bookmarks;
    use server::store::catalog::cache_fs::StoreCacheFs;
    use server::store::catalog::{BookmarkKey, StorePlatform};
    use ui::model::Tab;

    use super::{BookmarkSync, reading};
    use crate::nav::tests::on;
    use crate::tests::{Bench, ReadOnly};

    /// Serializes bookmark turn tests sharing the process-global counter.
    static TURN_TEST: Mutex<()> = Mutex::new(());

    #[test]
    fn retro_toggle_does_not_schedule_redundant_reload_unless_external_turn_changes() {
        let _serial = TURN_TEST.locked();
        let bench = on("retro-marks-no-extra-reload", Tab::Home);
        let mut sync = BookmarkSync::default();
        // Initial bookmark load settles synchronously.
        sync.follow(&bench.app, true);
        sync.follow(&bench.app, true);
        assert!(sync.lane.is_free());

        // Toggle one retro bookmark; harvesting must not start a reload.
        assert!(sync.mark(&bench.app, StorePlatform::Gba, "cobalt-wing"));
        sync.follow(&bench.app, true);
        bench.fake.lanes_apart.store(true, Ordering::Relaxed);
        let held = bench.fake.lane_pause.hold();
        assert!(sync.follow(&bench.app, true));
        assert!(sync.lane.is_free(), "retro toggle must not trigger extra bookmark reload");
        assert!(sync.is_bookmarked(StorePlatform::Gba, "cobalt-wing"));

        // External bookmark change still triggers a reload.
        let other = BookmarkKey::for_platform(StorePlatform::Snes, "amber-echo").unwrap();
        StoreCacheFs::default().toggle_bookmark(bench.app.sd.as_ref(), other, true).unwrap().unwrap();
        sync.follow(&bench.app, true);
        assert!(!sync.lane.is_free(), "external turn bump must trigger reload");
        drop(held);
        bench.fake.workers.settle();
        assert!(sync.follow(&bench.app, true));
        assert!(sync.is_bookmarked(StorePlatform::Snes, "amber-echo"));
    }

    #[test]
    fn noop_toggle_racing_external_turn_bump_reloads_external_edit() {
        let _serial = TURN_TEST.locked();
        let bench = on("retro-marks-noop-race", Tab::Home);
        let existing = BookmarkKey::for_platform(StorePlatform::Gba, "cobalt-wing").unwrap();
        StoreCacheFs::default().toggle_bookmark(bench.app.sd.as_ref(), existing.clone(), true).unwrap().unwrap();
        let turn_before = bookmarks::turn();

        // No-op toggle captures the locked turn before external writes.
        let outcome = reading::toggle_bookmark(bench.app.sd.as_ref(), existing, true);

        // Concurrent external edit bumps bookmarks::turn() by +1 after unlock.
        let other = BookmarkKey::for_platform(StorePlatform::Snes, "amber-echo").unwrap();
        StoreCacheFs::default().toggle_bookmark(bench.app.sd.as_ref(), other, true).unwrap().unwrap();
        assert_eq!(bookmarks::turn(), turn_before.wrapping_add(1));

        // Applying the no-op outcome keeps turn_before, forcing a reload.
        let mut sync = BookmarkSync::default();
        assert!(sync.apply(&bench.app, turn_before, true, outcome));
        assert_eq!(sync.turn, turn_before);
        bench.fake.lanes_apart.store(true, Ordering::Relaxed);
        let held = bench.fake.lane_pause.hold();
        sync.follow(&bench.app, true);
        assert!(!sync.lane.is_free(), "no-op toggle racing external +1 bump must trigger reload");
        drop(held);
        bench.fake.workers.settle();
        assert!(sync.follow(&bench.app, true));
        assert!(sync.is_bookmarked(StorePlatform::Gba, "cobalt-wing"));
        assert!(sync.is_bookmarked(StorePlatform::Snes, "amber-echo"));
    }

    #[test]
    fn failed_toggle_during_external_turn_bump_does_not_suppress_reload() {
        let _serial = TURN_TEST.locked();
        let writer = on("retro-marks-failed-race", Tab::Home);
        let bench = Bench::on(ReadOnly::card("retro-marks-failed-race"));
        let mut sync = BookmarkSync::default();
        sync.follow(&bench.app, true);
        sync.follow(&bench.app, true);
        assert!(sync.lane.is_free());

        // Queue a failing toggle on read-only SD while paused.
        assert!(sync.mark(&bench.app, StorePlatform::Gba, "cobalt-wing"));
        bench.fake.lanes_apart.store(true, Ordering::Relaxed);
        let held = bench.fake.lane_pause.hold();
        sync.follow(&bench.app, true);
        assert!(!sync.lane.is_free());

        // External write bumps turn by +1 while toggle waits.
        let other = BookmarkKey::for_platform(StorePlatform::Snes, "amber-echo").unwrap();
        StoreCacheFs::default().toggle_bookmark(writer.app.sd.as_ref(), other, true).unwrap().unwrap();

        drop(held);
        bench.fake.workers.settle();
        let held = bench.fake.lane_pause.hold();
        sync.follow(&bench.app, true);
        assert!(!sync.lane.is_free(), "external turn bump during failed toggle must trigger reload");
        drop(held);
        bench.fake.workers.settle();
        assert!(sync.follow(&bench.app, true));
        assert!(sync.is_bookmarked(StorePlatform::Snes, "amber-echo"));
    }
}
