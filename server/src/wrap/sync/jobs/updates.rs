//! Batch in-place core update Activity job runner.

use std::sync::Arc;

use super::CoreSource;
use crate::failure::Failure;
use crate::platform::{Fs, Installs, Titles};
use crate::state::{Job, JobEnd, Kind, Note, Reach, State, Subject};
use crate::wrap::install::{BatchOutcome, BatchUpdate, GameOutcome, GameUpdateResult, update_core_batch_with_progress};
use crate::wrap::updates::{CoreUpdateBatch, CoreUpdatePlan, InstalledWrapper};

/// Summary returned by a batch core update job.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoreUpdateReport {
    pub batches: Vec<BatchOutcome>,
    pub updated: usize,
    pub failed: usize,
    pub cancelled: usize,
}

/// Options for a batch core update job.
pub struct CoreUpdateOptions<'a> {
    pub cert_chain: &'a [u8],
    pub is_new_3ds: bool,
    pub job_name: &'a str,
}

#[inline(never)]
#[optimize(size)]
fn skipped_batch(batch: &CoreUpdateBatch, template_error: Option<Failure>, outcome: &GameOutcome) -> BatchOutcome {
    let results =
        batch.games.iter().map(|game| GameUpdateResult { title_id: game.title_id, outcome: outcome.clone() }).collect();
    BatchOutcome { core: batch.core.clone(), target_ver: batch.target_ver, template_error, results }
}

/// Plans, fetches each `.kct` once, and overwrites outdated wrappers.
#[inline(never)]
#[optimize(size)]
pub fn run_core_updates(
    fs: &dyn Fs,
    installs: &dyn Installs,
    titles: &dyn Titles,
    state: &Arc<State>,
    source: &CoreSource<'_>,
    installed: &[InstalledWrapper],
    options: &CoreUpdateOptions<'_>,
) -> Result<CoreUpdateReport, Failure> {
    let plan = CoreUpdatePlan::build(installed, source.manifest, options.is_new_3ds);
    if plan.is_empty() {
        return Ok(CoreUpdateReport::default());
    }
    let total_games = plan.game_count() as u64;
    let job = Job::new(Kind::Install, Subject::Title(options.job_name.into()));
    let Some(active) = state.begin_unless(job, total_games, Reach::Anywhere, Job::removes_tickets) else {
        state.log(Note::install_failed(options.job_name, 0, Failure::SweepRunning));
        return Err(Failure::SweepRunning);
    };
    active.transfer.set_counts_items(true);
    let transfer = active.transfer.clone();
    let stop = || transfer.is_cancelled();

    let mut report = CoreUpdateReport::default();
    let mut total_bytes = 0u64;
    let mut first_failure: Option<Failure> = None;
    let mut stopped = false;

    for batch in &plan.batches {
        if stopped || stop() {
            stopped = true;
            let outcome = skipped_batch(batch, None, &GameOutcome::SkippedCancelled);
            report.cancelled += outcome.cancelled_count();
            report.batches.push(outcome);
            continue;
        }
        let req =
            super::CoreRequest { manifest: source.manifest, core_key: &batch.core, is_new_3ds: options.is_new_3ds };
        let (kct_path, _core_guard) = match source.sync.ensure_core_kct_guarded(fs, state, source.fetcher, &req, &stop)
        {
            Ok(ready) => ready,
            Err(err) if err.failure() == Failure::Cancelled => {
                stopped = true;
                let outcome = skipped_batch(batch, None, &GameOutcome::SkippedCancelled);
                report.cancelled += outcome.cancelled_count();
                report.batches.push(outcome);
                continue;
            }
            Err(err) => {
                let fail = err.failure();
                first_failure.get_or_insert(fail);
                let outcome = skipped_batch(batch, Some(fail), &GameOutcome::Failed(fail));
                transfer.add_done(outcome.failed_count() as u64);
                report.failed += outcome.failed_count();
                report.batches.push(outcome);
                continue;
            }
        };
        let on_game = |res: &GameUpdateResult| {
            if !matches!(res.outcome, GameOutcome::SkippedCancelled | GameOutcome::Failed(Failure::Cancelled)) {
                transfer.add_done(1);
            }
        };
        let update =
            BatchUpdate { kct_path: &kct_path, batch, cert_chain: options.cert_chain, is_new_3ds: options.is_new_3ds };
        let outcome = update_core_batch_with_progress(fs, installs, &update, &stop, &on_game);
        if outcome.template_error.is_some() {
            transfer.add_done(outcome.failed_count() as u64);
        }
        for item in &outcome.results {
            match &item.outcome {
                GameOutcome::Updated(done) => total_bytes = total_bytes.saturating_add(done.total_bytes),
                GameOutcome::Failed(Failure::Cancelled) | GameOutcome::SkippedCancelled => stopped = true,
                GameOutcome::Failed(fail) => {
                    first_failure.get_or_insert(*fail);
                }
            }
        }
        report.updated += outcome.updated_count();
        report.failed += outcome.failed_count();
        report.cancelled += outcome.cancelled_count();
        report.batches.push(outcome);
    }

    if report.updated > 0 {
        titles.forget_titles();
    }
    if stopped || stop() {
        state.log(Note::install_cancelled(options.job_name, total_bytes));
        active.end(JobEnd::Cancelled);
    } else if let Some(fail) = first_failure {
        state.log(Note::install_failed(options.job_name, total_bytes, fail));
        active.end(JobEnd::Failed(fail.into()));
    } else {
        state.log(Note::install_done(options.job_name, total_bytes));
        active.end(JobEnd::Done);
    }
    Ok(report)
}
