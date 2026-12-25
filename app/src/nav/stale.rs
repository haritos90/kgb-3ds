//! Which lists the jobs that ended may have made stale.

use std::sync::Arc;

use server::browse::DirStatsCache;
use server::music::folder::is_playable_name;
use server::paths;
use server::state::{Finished, FinishedJob, JobEnd, Kind, Subject, Transfer};

use crate::app::App;

/// Installs counted as done and as failed.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Installs {
    ok: u32,
    failed: u32,
}

/// Whether `kind` may change files on the card.
pub(super) fn is_changer(kind: Kind) -> bool {
    !matches!(kind, Kind::TitleScan | Kind::Check | Kind::Download | Kind::Hash | Kind::Measure | Kind::Queued)
}

/// What the last tick saw.
#[derive(Default)]
pub struct Seen {
    running: Vec<Arc<Transfer>>,
    installs: Installs,
    /// Last seen finished stamp, catching jobs that end quickly.
    finished_stamp: u32,
}

/// What changed since the last tick.
pub struct Changes {
    /// Jobs listed then and gone now.
    pub ended: Vec<Arc<Transfer>>,
    /// A changing job entered finished since the last tick.
    pub has_finished_changer: bool,
    /// An install ended, so the titles changed.
    pub has_installed: bool,
}

impl Changes {
    /// Whether a job that may write to the card ended.
    pub fn has_changer(&self) -> bool {
        self.has_finished_changer || self.ended.iter().any(|job| is_changer(job.job().kind))
    }
}

impl Seen {
    /// Starts from the finished list already restored at launch.
    pub fn starting(app: &App) -> Seen {
        Seen { finished_stamp: app.state.finished_stamp(), ..Seen::default() }
    }

    /// Notes the jobs and installs now; what changed since.
    pub fn take(&mut self, app: &App) -> Changes {
        let running = app.state.transfers();
        let ended = self.running.drain(..).filter(|old| running.iter().all(|job| job.id() != old.id())).collect();
        self.running = running;
        let has_finished_changer = self.take_finished_changer(app);
        let ok = app.state.installs_ok();
        let installs = Installs { ok, failed: app.state.installs_failed() };
        let installed = installs != self.installs;
        self.installs = installs;
        Changes { ended, has_finished_changer, has_installed: installed }
    }

    /// Whether a changing job finished since the last tick.
    fn take_finished_changer(&mut self, app: &App) -> bool {
        if app.state.finished_stamp() == self.finished_stamp {
            return false;
        }
        let Some(snapshot) = app.state.finished_since(Some(self.finished_stamp)) else {
            return false;
        };
        let added = snapshot.stamp.wrapping_sub(self.finished_stamp) as usize;
        self.finished_stamp = snapshot.stamp;
        snapshot.items.iter().rev().take(added).any(|item| match &item.row {
            Finished::Job(done) => is_changer(done.job.kind),
            Finished::Install(_) => false,
        })
    }
}

/// Finished jobs and overflow signal since the previous tick.
#[derive(Default)]
pub struct BrowseChanges {
    pub jobs: Vec<FinishedJob>,
    pub overflowed: bool,
}

/// Finished jobs tracked once for both Music and Files caches.
#[derive(Default)]
pub struct BrowseDone {
    seen: Option<u32>,
    last_seq: u64,
}

impl BrowseDone {
    /// Starts from the finished list already restored at launch.
    pub fn starting(app: &App) -> BrowseDone {
        match app.state.finished_since(None) {
            Some(snapshot) => {
                let last_seq = snapshot
                    .items
                    .iter()
                    .filter_map(|item| match &item.row {
                        Finished::Job(ended) => Some(ended.seq),
                        Finished::Install(_) => None,
                    })
                    .max()
                    .unwrap_or(0)
                    .max(snapshot.evicted_seq);
                BrowseDone { seen: Some(snapshot.stamp), last_seq }
            }
            None => BrowseDone { seen: Some(app.state.finished_stamp()), last_seq: 0 },
        }
    }

    /// Returns newly finished jobs since the previous call.
    pub fn take(&mut self, app: &App) -> BrowseChanges {
        let Some(snapshot) = app.state.finished_since(self.seen) else {
            return BrowseChanges::default();
        };
        self.seen = Some(snapshot.stamp);
        let overflowed = snapshot.evicted_seq > self.last_seq;
        let mut max_seq = self.last_seq.max(snapshot.evicted_seq);
        let jobs = snapshot
            .items
            .into_iter()
            .filter_map(|item| match item.row {
                Finished::Job(ended) if ended.seq > self.last_seq => {
                    max_seq = max_seq.max(ended.seq);
                    Some(ended)
                }
                _ => None,
            })
            .collect();
        self.last_seq = max_seq;
        BrowseChanges { jobs, overflowed }
    }
}

/// Updates shared `DirStatsCache` once for a finished job.
pub fn apply_dir_stats(dirs: &DirStatsCache, ended: &FinishedJob, is_known_folder: impl Fn(&str) -> bool) {
    let job = &ended.job;
    match job.kind {
        Kind::Upload => match &job.subject {
            Subject::Path(path) if ended.end == JobEnd::Done => dirs.apply_upload(path, is_playable_name(path)),
            Subject::Path(path) => dirs.mark_dirty_ancestors(paths::parent(path)),
            Subject::InFolder { folder, .. } => dirs.mark_dirty_tree(folder),
            _ => dirs.mark_dirty_tree("/"),
        },
        Kind::Replace => match &job.subject {
            Subject::Path(_) if ended.end == JobEnd::Done => {}
            Subject::Path(path) => dirs.mark_dirty_ancestors(paths::parent(path)),
            Subject::InFolder { folder, .. } => dirs.mark_dirty_tree(folder),
            _ => dirs.mark_dirty_tree("/"),
        },
        Kind::Delete => {
            if !ended.deleted.is_empty() {
                for (path, is_folder) in &ended.deleted {
                    dirs.apply_delete(path, is_playable_name(path), *is_folder || is_known_folder(path));
                }
                if ended.end == JobEnd::Done {
                    return;
                }
            }
            match &job.subject {
                Subject::Path(path) if ended.end == JobEnd::Done => {
                    dirs.apply_delete(path, is_playable_name(path), is_known_folder(path));
                }
                Subject::Path(path) => dirs.mark_dirty_tree(path),
                Subject::InFolder { folder, .. } => dirs.mark_dirty_tree(folder),
                _ => dirs.mark_dirty_tree("/"),
            }
        }
        Kind::NewFolder => match &job.subject {
            Subject::Path(path) if ended.end == JobEnd::Done => dirs.apply_new_folder(path),
            Subject::Path(path) => dirs.mark_dirty_ancestors(paths::parent(path)),
            Subject::InFolder { folder, .. } => dirs.mark_dirty_tree(folder),
            _ => dirs.mark_dirty_tree("/"),
        },
        Kind::Rename => match &job.subject {
            Subject::Path(path) => dirs.mark_dirty_tree(paths::parent(path)),
            Subject::InFolder { folder, .. } => dirs.mark_dirty_tree(folder),
            _ => dirs.mark_dirty_tree("/"),
        },
        Kind::Copy | Kind::Move | Kind::Extract | Kind::Convert | Kind::Undo => dirs.mark_dirty_tree("/"),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use server::browse::{DirStats, DirStatsCache};
    use server::files;
    use server::state::{FinishedInstall, Job, JobEnd, Kind, Reach, Subject};
    use server::storage::{Change, Pace};
    use ui::model::{Tab, Touch};

    use super::{BrowseDone, apply_dir_stats};
    use crate::tests::{Bench, answered, wav};
    use crate::whole::FsExt;

    fn finish_upload(bench: &Bench, idx: usize) {
        bench
            .app
            .state
            .begin(Job::new(Kind::Upload, Subject::Path(format!("/music/t{idx:02}.wav"))), 0, Reach::Anywhere)
            .end(JobEnd::Done);
    }

    fn finish_install(bench: &Bench, idx: usize) {
        bench.app.state.finish_install(FinishedInstall::new(&format!("pkg{idx:02}.cia"), 1, Duration::ZERO, None));
    }

    #[test]
    fn browse_done_detects_ring_overflow_and_keeps_incremental_under_capacity() {
        let bench = Bench::new("stale-ring-overflow", None);
        let mut done = BrowseDone::starting(&bench.app);

        // Exactly 32 jobs fit without overflowing.
        for i in 0..32 {
            finish_upload(&bench, i);
        }
        let batch = done.take(&bench.app);
        assert!(!batch.overflowed, "32 jobs fit in finished ring");
        assert_eq!(batch.jobs.len(), 32);

        // Next 32 jobs evict only already-consumed jobs: no overflow.
        for i in 32..64 {
            finish_upload(&bench, i);
        }
        let second = done.take(&bench.app);
        assert!(!second.overflowed, "evicting already-seen jobs is not overflow");
        assert_eq!(second.jobs.len(), 32);

        // Repeating scans without eviction never signal overflow.
        for _ in 0..4 {
            bench.app.state.begin(Job::from(Kind::TitleScan), 0, Reach::Anywhere).end(JobEnd::Done);
        }
        let scans = done.take(&bench.app);
        assert!(!scans.overflowed);

        // 33 jobs between ticks evict an unseen job and overflow.
        for i in 64..97 {
            finish_upload(&bench, i);
        }
        let burst = done.take(&bench.app);
        assert!(burst.overflowed, "33 jobs between polls must flag overflow");
        assert_eq!(burst.jobs.len(), 32);

        // Subsequent normal job clears overflow signal cleanly.
        finish_upload(&bench, 97);
        let calm = done.take(&bench.app);
        assert!(!calm.overflowed, "normal tick after overflow stays incremental");
        assert_eq!(calm.jobs.len(), 1);
    }

    #[test]
    fn browse_done_detects_overflow_before_first_take() {
        let bench = Bench::new("stale-ring-first-overflow", None);
        let mut done = BrowseDone::starting(&bench.app);
        for i in 0..35 {
            finish_upload(&bench, i);
        }
        let first = done.take(&bench.app);
        assert!(first.overflowed, "overflow from last_seq == 0 must be caught");
        assert_eq!(first.jobs.len(), 32);
    }

    #[test]
    fn browse_done_handles_installs_evicting_all_jobs_on_start_and_take() {
        // Pre-start installs evict a job; starting must not overflow.
        let bench = Bench::new("stale-installs-evict-start", None);
        finish_upload(&bench, 0);
        for i in 0..32 {
            finish_install(&bench, i);
        }
        let mut started = BrowseDone::starting(&bench.app);
        finish_install(&bench, 32);
        let after_start = started.take(&bench.app);
        assert!(!after_start.overflowed, "starting records evicted_seq even with zero jobs");
        assert!(after_start.jobs.is_empty());

        // Installs evicting an unseen job overflow once, then calm down.
        let bench2 = Bench::new("stale-installs-evict-take", None);
        let mut live = BrowseDone::starting(&bench2.app);
        finish_upload(&bench2, 0);
        for i in 0..32 {
            finish_install(&bench2, i);
        }
        let burst = live.take(&bench2.app);
        assert!(burst.overflowed, "installs evicting unseen job must flag overflow");
        assert!(burst.jobs.is_empty());

        finish_install(&bench2, 32);
        let calm = live.take(&bench2.app);
        assert!(!calm.overflowed, "last_seq advances to evicted_seq when no jobs remain");
        assert!(calm.jobs.is_empty());
    }

    #[test]
    fn dot_named_folder_delete_dirties_ancestors_while_txt_keeps_clean() {
        let bench = Bench::new("stale-dot-folder-delete", None);
        let sd = bench.app.sd.as_ref();
        sd.mkdirs("/music/R.E.M.").unwrap();
        sd.mkdirs("/music/Vol. 1").unwrap();
        sd.write_all("/music/keep.wav", &wav()).unwrap();
        sd.write_all("/music/notes.txt", b"hi").unwrap();
        sd.write_all("/music/R.E.M./01.wav", &wav()).unwrap();
        sd.write_all("/music/Vol. 1/02.wav", &wav()).unwrap();

        let dirs = DirStatsCache::default();
        let seeded = DirStats {
            direct_songs: 1,
            recursive_songs: 3,
            direct_items: 4,
            is_capped: false,
            is_complete: true,
            is_dirty: false,
        };
        dirs.put_walked("/music".into(), seeded, dirs.epoch());
        let mut done = BrowseDone::starting(&bench.app);

        // Deleting a non-audio .txt file does not dirty song counts.
        files::run(sd, &bench.app.state, files::Job::Delete, &["/music/notes.txt".into()], "", Reach::Anywhere);
        let batch = done.take(&bench.app);
        assert_eq!(batch.jobs.len(), 1);
        assert_eq!(batch.jobs[0].deleted, [("/music/notes.txt".into(), false)]);
        apply_dir_stats(&dirs, &batch.jobs[0], |_| false);
        let after_txt = dirs.find("/music").unwrap();
        assert!(!after_txt.is_dirty, "non-audio file keeps ancestor clean");
        assert_eq!((after_txt.recursive_songs, after_txt.direct_items), (3, 3));

        // Deleting an uncached dot-named folder dirties /music.
        files::run(sd, &bench.app.state, files::Job::Delete, &["/music/R.E.M.".into()], "", Reach::Anywhere);
        let batch = done.take(&bench.app);
        assert_eq!(batch.jobs.len(), 1);
        assert_eq!(batch.jobs[0].deleted, [("/music/R.E.M.".into(), true)]);
        apply_dir_stats(&dirs, &batch.jobs[0], |_| false);
        let after_dir = dirs.find("/music").unwrap();
        assert!(after_dir.is_dirty, "dot-named folder delete marks ancestor dirty");
        assert_eq!(after_dir.direct_items, 2);

        // Multi-item delete applies each deleted folder and file accurately.
        dirs.put_walked("/music".into(), DirStats { direct_items: 2, recursive_songs: 2, ..seeded }, dirs.epoch());
        files::run(
            sd,
            &bench.app.state,
            files::Job::Delete,
            &["/music/Vol. 1".into(), "/music/keep.wav".into()],
            "",
            Reach::Anywhere,
        );
        let batch = done.take(&bench.app);
        assert_eq!(batch.jobs.len(), 1);
        assert_eq!(batch.jobs[0].deleted, [("/music/Vol. 1".into(), true), ("/music/keep.wav".into(), false)]);
        apply_dir_stats(&dirs, &batch.jobs[0], |_| false);
        let after_multi = dirs.find("/music").unwrap();
        assert!(after_multi.is_dirty, "multi-item delete with dot folder marks dirty");
        assert_eq!(after_multi.direct_items, 0);
    }

    #[test]
    fn music_recounts_after_deleting_uncached_dot_named_folder() {
        let mut bench = Bench::new("stale-dot-folder-music", Some(&answered()));
        bench.app.sd.mkdirs("/3ds").unwrap();
        bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
        bench.app.sd.mkdirs("/music/Albums/Vol. 1").unwrap();
        bench.app.sd.mkdirs("/music/Albums/Keep").unwrap();
        bench.app.sd.write_all("/music/Albums/Vol. 1/a.wav", &wav()).unwrap();
        bench.app.sd.write_all("/music/Albums/Vol. 1/b.wav", &wav()).unwrap();
        bench.app.sd.write_all("/music/Albums/Keep/c.wav", &wav()).unwrap();
        bench.app.sd.write_all("/music/Albums/notes.txt", b"info").unwrap();

        // Seed Albums stats while Vol. 1 stays uncached.
        let seeded = DirStats {
            direct_songs: 0,
            recursive_songs: 3,
            direct_items: 3,
            is_capped: false,
            is_complete: true,
            is_dirty: false,
        };
        bench.app.dirs.put_walked("/music/Albums".into(), seeded, bench.app.dirs.epoch());
        for _ in 0..3 {
            bench.nav.tick(&bench.app, true);
        }
        bench.tap(Touch::Tab(Tab::Music));
        bench.screens();
        assert!(bench.app.dirs.find("/music/Albums/Vol. 1").is_none());
        assert!(!bench.nav.music.is_known_folder("/music/Albums/Vol. 1"));
        assert!(!bench.app.dirs.find("/music/Albums").unwrap().is_dirty);

        // Deleting non-audio notes.txt keeps Albums clean.
        assert!(
            bench
                .nav
                .files
                .start(
                    &bench.app,
                    Change::Delete { paths: vec!["/music/Albums/notes.txt".into()], pace: Pace::Foreground }
                )
                .is_none()
        );
        bench.nav.follow_browse_changes(&bench.app);
        assert!(!bench.app.dirs.find("/music/Albums").unwrap().is_dirty);
        assert_eq!(bench.app.dirs.find("/music/Albums").unwrap().recursive_songs, 3);

        // Deleting uncached Vol. 1 dirties Albums and recounts.
        assert!(
            bench
                .nav
                .files
                .start(
                    &bench.app,
                    Change::Delete { paths: vec!["/music/Albums/Vol. 1".into()], pace: Pace::Foreground }
                )
                .is_none()
        );
        bench.nav.follow_browse_changes(&bench.app);
        assert!(bench.app.dirs.find("/music/Albums").unwrap().is_dirty);
        bench.screens();
        assert_eq!(bench.app.dirs.find("/music/Albums").unwrap().recursive_songs, 1);
        assert!(!bench.app.dirs.find("/music/Albums").unwrap().is_dirty);
    }
}
