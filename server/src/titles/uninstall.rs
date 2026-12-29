//! Uninstalls as jobs: one per title, however many parts.

use std::io;
use std::sync::Arc;

use crate::failure::{Failure, Fault};
use crate::platform::{Media, Titles};
use crate::state::Note;
use crate::state::{Active, Job, JobEnd, Kind, Reach, State, Subject};

/// One installed part an uninstall removes.
#[derive(Clone, Debug)]
pub struct Removal {
    pub id: u64,
    pub media: Media,
    pub size: u64,
    /// Names it in a failure's log line.
    pub name: String,
}

/// Result of removing a title's parts before ending its job.
pub(super) struct Outcome {
    pub(super) failure: Option<io::Error>,
    removed: usize,
}

/// One job `name` removes `parts`; the first failure comes back.
pub fn uninstall(system: &dyn Titles, state: &Arc<State>, name: &str, parts: &[Removal]) -> io::Result<()> {
    let (job, outcome) = run(system, state, name, parts)?;
    finish(state, job, name, parts.len(), outcome)
}

/// Removes `parts` as one job; end with `finish`.
#[optimize(size)]
pub(super) fn run(
    system: &dyn Titles,
    state: &Arc<State>,
    name: &str,
    parts: &[Removal],
) -> io::Result<(Active, Outcome)> {
    let total = parts.iter().map(|part| part.size).sum();
    let job = Job::new(Kind::Uninstall, Subject::Title(name.into()));
    let Some(job) = state.begin_unless(job, total, Reach::Anywhere, Job::is_wrapper_conflict) else {
        let failure = if state.is_removing_tickets() { Failure::SweepRunning } else { Failure::AlreadyRunning };
        return Err(failure.io(io::ErrorKind::ResourceBusy));
    };
    let (mut failure, mut removed) = (None, 0);
    for part in parts {
        if job.transfer.is_cancelled() {
            break;
        }
        match system.delete_title(part.id, part.media) {
            Ok(()) => {
                removed += 1;
                job.transfer.add_done(part.size);
                state.log(Note::title_uninstalled(&format!("{:016X}", part.id)));
            }
            Err(error) => {
                state.log(Note::title_uninstall_failed(&part.name, &error));
                failure.get_or_insert(error);
            }
        }
    }
    Ok((job, Outcome { failure, removed }))
}

/// Logs any cancellation, ends `job`, and returns any failure.
pub(super) fn finish(state: &State, job: Active, name: &str, parts: usize, outcome: Outcome) -> io::Result<()> {
    let end = match &outcome.failure {
        Some(error) => JobEnd::Failed(Fault::of_io(error)),
        None if job.transfer.is_cancelled() => {
            state.log(Note::title_uninstall_cancelled(name, outcome.removed as u64, parts as u64));
            JobEnd::Cancelled
        }
        None => JobEnd::Done,
    };
    job.end(end);
    outcome.failure.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::config::Settings;
    use crate::host::HostSystem;
    use crate::platform::{InstallMode, Installs, Package, Title};
    use crate::state::Finished;

    const GAME: u64 = 0x0004_0000_0012_6300;
    const UPDATE: u64 = 0x0004_000E_0012_6300;

    fn part(id: u64, size: u64) -> Removal {
        Removal { id, media: Media::Sd, size, name: format!("{id:016X}") }
    }

    /// Installs `id` with `size` bytes, as one short write.
    fn installed(system: &HostSystem, id: u64, size: usize) {
        let mut sink = system.begin_install(Package::Cia, id, Media::Sd, InstallMode::Replace).unwrap();
        sink.write(&vec![0; size]).unwrap();
        sink.finish().unwrap();
    }

    fn jobs(state: &State) -> Vec<(Subject, u64, u64, JobEnd)> {
        let job = |finished: Finished| match finished {
            Finished::Job(ended) if ended.job.kind == Kind::Uninstall => {
                Some((ended.job.subject, ended.done, ended.total, ended.end))
            }
            Finished::Job(_) | Finished::Install(_) => None,
        };
        state.finished().into_iter().filter_map(job).collect()
    }

    #[test]
    fn one_job_frees_every_part_and_ends_ok() {
        let system = HostSystem::default();
        installed(&system, GAME, 900);
        installed(&system, UPDATE, 100);
        let state = State::new(Settings::default());
        assert!(uninstall(&system, &state, "Game · Base, Update", &[part(GAME, 900), part(UPDATE, 100)]).is_ok());
        assert_eq!(jobs(&state), [(Subject::Title("Game · Base, Update".into()), 1000, 1000, JobEnd::Done)]);
        assert!(system.titles(false).unwrap().is_empty() && state.transfer_count() == 0);
    }

    /// A console that cancels the job after each removal.
    struct Stopping {
        inner: HostSystem,
        state: Arc<State>,
    }

    impl Titles for Stopping {
        fn own_title(&self) -> Option<(u64, Media)> {
            self.inner.own_title()
        }
        fn titles(&self, reads_names: bool) -> io::Result<Vec<Title>> {
            self.inner.titles(reads_names)
        }
        fn delete_title(&self, id: u64, media: Media) -> io::Result<()> {
            self.inner.delete_title(id, media)?;
            self.state.with_transfers(|list| list.iter().for_each(|transfer| transfer.cancel()));
            Ok(())
        }
    }

    #[test]
    fn a_stop_ends_the_job_between_parts() {
        let state = State::new(Settings::default());
        let system = Stopping { inner: HostSystem::default(), state: state.clone() };
        installed(&system.inner, GAME, 900);
        installed(&system.inner, UPDATE, 100);
        assert!(uninstall(&system, &state, "Game", &[part(GAME, 900), part(UPDATE, 100)]).is_ok());
        assert_eq!(jobs(&state), [(Subject::Title("Game".into()), 900, 1000, JobEnd::Cancelled)]);
        let left: Vec<u64> = system.titles(false).unwrap().iter().map(|title| title.id).collect();
        assert_eq!(left, [UPDATE]);
        let line = state.with_log_since(0, |mut fresh| {
            fresh.lines.next_back().map(|line| line.text(lang::Language::DEFAULT.locale()))
        });
        assert_eq!(line.as_deref(), Some("UNINSTALL Game: cancelled, 1 of 2 parts removed"));
    }

    #[test]
    fn a_part_that_stays_fails_the_job_and_each_try_keeps_its_row() {
        let system = HostSystem::default();
        let state = State::new(Settings::default());
        assert!(uninstall(&system, &state, "Game", &[part(GAME, 900)]).is_err());
        assert!(uninstall(&system, &state, "Game", &[part(GAME, 900)]).is_err());
        let fault = Fault::from(Failure::UnknownTitle);
        let failed = (Subject::Title("Game".into()), 0, 900, JobEnd::Failed(fault));
        assert_eq!(jobs(&state), [failed.clone(), failed]);
    }

    #[test]
    fn conflicts_exclude_title_jobs_but_allow_file_transfers() {
        let system = HostSystem::default();
        installed(&system, GAME, 900);
        let state = State::new(Settings::default());

        for kind in [Kind::Install, Kind::Queued, Kind::Uninstall] {
            let active = state.begin(Job::new(kind, Subject::Title("Busy".into())), 1, Reach::Anywhere);
            let err = uninstall(&system, &state, "Game", &[part(GAME, 900)]).unwrap_err();
            assert_eq!(Failure::carried(&err), Some(Failure::AlreadyRunning), "{kind:?}");
            active.end(JobEnd::Done);
        }
        let sweep = state.begin(Job::new(Kind::Delete, Subject::UnusedTickets), 1, Reach::Anywhere);
        let err = uninstall(&system, &state, "Game", &[part(GAME, 900)]).unwrap_err();
        assert_eq!(Failure::carried(&err), Some(Failure::SweepRunning));
        sweep.end(JobEnd::Done);

        // Unrelated file copy still runs alongside title uninstall.
        let copy = state.begin(Job::new(Kind::Copy, Subject::Items(1)), 100, Reach::Anywhere);
        assert!(uninstall(&system, &state, "Game", &[part(GAME, 900)]).is_ok());
        copy.end(JobEnd::Done);
        assert!(system.titles(false).unwrap().is_empty());
    }
}
