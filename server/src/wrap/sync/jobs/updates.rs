//! Batch in-place core update Activity job runner.

use std::sync::Arc;

use lang::Language;

use super::super::SyncError;
use super::{CoreSource, TransferHooks, is_protected_title, transfer_stopped};
use crate::failure::Failure;
use crate::paths;
use crate::platform::{CoreMode, Fs, Installs, Media, Runner, Title, Titles};
use crate::retroarch::System;
use crate::state::{Job, JobEnd, Kind, Note, Reach, State, Subject};
use crate::wrap::install::{BatchOutcome, BatchUpdate, GameOutcome, GameUpdateResult, update_core_batch_hooks};
use crate::wrap::is_safe_title_id;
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
    let stop = transfer_stopped(&transfer);
    let batch_hooks = TransferHooks { transfer: &transfer, tracks_bytes: false };

    let mut report = CoreUpdateReport::default();
    let mut total_bytes = 0u64;
    let mut first_failure: Option<Failure> = None;
    let mut stopped = false;

    for batch in &plan.batches {
        let fetched = if stopped || transfer.is_cancelled() {
            Err(SyncError::Cancelled)
        } else {
            let req =
                super::CoreRequest { manifest: source.manifest, core_key: &batch.core, is_new_3ds: options.is_new_3ds };
            source.sync.ensure_core_kct_guarded(fs, state, source.fetcher, &req, &stop)
        };
        let outcome = match fetched {
            Ok((kct_path, _core_guard)) => {
                let update = BatchUpdate {
                    kct_path: &kct_path,
                    batch,
                    cert_chain: options.cert_chain,
                    is_new_3ds: options.is_new_3ds,
                };
                let outcome = update_core_batch_hooks(fs, installs, &update, &batch_hooks);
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
                outcome
            }
            Err(err) if err.failure() == Failure::Cancelled => {
                stopped = true;
                skipped_batch(batch, None, &GameOutcome::SkippedCancelled)
            }
            Err(err) => {
                let fail = err.failure();
                first_failure.get_or_insert(fail);
                let outcome = skipped_batch(batch, Some(fail), &GameOutcome::Failed(fail));
                transfer.add_done(outcome.failed_count() as u64);
                outcome
            }
        };
        report.updated += outcome.updated_count();
        report.failed += outcome.failed_count();
        report.cancelled += outcome.cancelled_count();
        report.batches.push(outcome);
    }

    if report.updated > 0 {
        titles.forget_titles();
    }
    if stopped || transfer.is_cancelled() {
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

/// Collects eligible SD core wrappers from in-memory console titles.
#[inline(never)]
#[optimize(size)]
pub fn collect_installed_wrappers(titles: &[Title], language: Language) -> Vec<InstalledWrapper> {
    let mut out = Vec::new();
    for title in titles {
        if title.media != Some(Media::Sd) || !is_safe_title_id(title.id) || is_protected_title(title.id) {
            continue;
        }
        let Some(starts) = title.starts.as_deref() else { continue };
        if starts.is_there != Some(true) {
            continue;
        }
        let Some(rom_path) = starts.card_path() else { continue };
        let Runner::Core(info) = &starts.runner else { continue };
        if info.mode != CoreMode::Own {
            continue;
        }
        let Some(core_ver) = info.version.filter(|&ver| ver > 0) else { continue };
        let named = title.named.as_deref();
        let short_name = named
            .map(|item| item.name.as_str())
            .filter(|name| !name.is_empty())
            .or_else(|| (!title.name.is_empty()).then_some(title.name.as_str()))
            .unwrap_or_else(|| paths::stem(rom_path))
            .to_string();
        let long_name = named
            .and_then(|item| item.full_name.as_deref())
            .filter(|name| !name.is_empty())
            .unwrap_or(&short_name)
            .to_string();
        let publisher = named
            .map(|item| item.publisher.as_str())
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .or_else(|| System::of(rom_path).map(|sys| language.text(sys.name()).to_string()))
            .unwrap_or_default();
        out.push(InstalledWrapper {
            title_id: title.id,
            core: info.key.clone(),
            core_ver,
            rom_path: rom_path.to_string(),
            short_name,
            long_name,
            publisher,
            icon_rgb8: None,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{CoreInfo, Named, Starts};
    use crate::title_id;

    fn title(id: u64, media: Option<Media>, starts: Option<Starts>, named: Option<Named>, name: &str) -> Title {
        Title {
            id,
            media,
            name: name.into(),
            named: named.map(Arc::new),
            starts: starts.map(Arc::new),
            ..Title::default()
        }
    }

    fn core_starts(path: &str, key: &str, version: Option<u16>, mode: CoreMode, is_there: Option<bool>) -> Starts {
        Starts {
            path: path.into(),
            is_there,
            code: String::new(),
            runner: Runner::Core(CoreInfo { key: key.into(), version, mode }),
        }
    }

    #[test]
    fn collects_only_eligible_sd_own_core_wrappers_preserving_metadata() {
        let full_named = Named {
            name: "Starlight".into(),
            full_name: Some("Starlight Harbor DX".into()),
            publisher: "Harbor Soft".into(),
            ..Named::default()
        };
        let own = |path, key, ver, there| Some(core_starts(path, key, ver, CoreMode::Own, there));
        let shared = Some(core_starts("/roms/gb/Shared.gb", "gambatte", Some(1), CoreMode::Shared, Some(true)));
        let titles = vec![
            title(
                0x0004_0000_0F10_0100,
                Some(Media::Sd),
                own("/roms/gb/Starlight Harbor.gb", "gambatte", Some(1), Some(true)),
                Some(full_named),
                "Ignored",
            ),
            title(
                0x0004_0000_0F10_0200,
                Some(Media::Sd),
                own("/roms/snes/Lantern Quest.sfc", "snes9x2010", Some(2), Some(true)),
                None,
                "Lantern Quest",
            ),
            title(
                0x0004_0000_0F10_0300,
                Some(Media::Nand),
                own("/roms/gb/Nand.gb", "gambatte", Some(1), Some(true)),
                None,
                "Nand",
            ),
            title(
                0x0004_0000_0F10_0400,
                Some(Media::Sd),
                own("/roms/gb/Missing.gb", "gambatte", Some(1), Some(false)),
                None,
                "Missing",
            ),
            title(0x0004_0000_0F10_0500, Some(Media::Sd), shared, None, "Shared"),
            title(
                0x0004_0000_0F10_0600,
                Some(Media::Sd),
                own("/roms/gb/NoVer.gb", "gambatte", None, Some(true)),
                None,
                "NoVer",
            ),
            title(
                0x0004_0000_0F10_0700,
                Some(Media::Sd),
                own("/roms/gb/ZeroVer.gb", "gambatte", Some(0), Some(true)),
                None,
                "ZeroVer",
            ),
            title(
                0x0004_0000_0005_5D00,
                Some(Media::Sd),
                own("/roms/gb/Unsafe.gb", "gambatte", Some(1), Some(true)),
                None,
                "Unsafe",
            ),
            title(title_id::OWN, Some(Media::Sd), own("/roms/gb/Own.gb", "gambatte", Some(1), Some(true)), None, "Own"),
        ];

        let collected = collect_installed_wrappers(&titles, Language::DEFAULT);
        assert_eq!(collected.len(), 2);
        assert_eq!(collected[0].title_id, 0x0004_0000_0F10_0100);
        assert_eq!((collected[0].core.as_str(), collected[0].core_ver), ("gambatte", 1));
        assert_eq!(
            (collected[0].short_name.as_str(), collected[0].long_name.as_str(), collected[0].publisher.as_str()),
            ("Starlight", "Starlight Harbor DX", "Harbor Soft")
        );
        assert!(collected[0].icon_rgb8.is_none());

        assert_eq!(collected[1].title_id, 0x0004_0000_0F10_0200);
        assert_eq!((collected[1].core.as_str(), collected[1].core_ver), ("snes9x2010", 2));
        assert_eq!(
            (collected[1].short_name.as_str(), collected[1].long_name.as_str(), collected[1].publisher.as_str()),
            ("Lantern Quest", "Lantern Quest", "Super NES")
        );
        assert!(collected[1].icon_rgb8.is_none());
    }
}
