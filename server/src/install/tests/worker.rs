//! The queue's thread, ended early by a job.

use super::super::errand::{Errand, Turn};
use super::*;

pub(super) struct Calls(pub(super) fn());

impl Errand for Calls {
    fn run(self: Box<Self>, _: &mut Turn<'_>) -> Result<()> {
        (self.0)();
        Ok(())
    }
}

#[test]
fn a_job_that_ends_the_thread_fails_and_the_next_ones_run() {
    let (installer, state, _fs) = installer_in("worker-ended").unwrap();
    let slot = installer.reserve().unwrap();
    installer.queue_errand("dies", Versions::default(), None, Box::new(Calls(|| panic!("an errand dies")))).unwrap();
    installer.queue_errand("waits", Versions::default(), None, Box::new(Calls(|| {}))).unwrap();
    drop(slot);
    settled(&state);
    installer.queue_errand("comes later", Versions::default(), None, Box::new(Calls(|| {}))).unwrap();
    settled(&state);
    let ends = state.finished_installs().into_iter().map(|install| (install.name, install.failure));
    let ends: Vec<_> = ends.map(|(name, fault)| (name, fault.map(|fault| fault.failure))).collect();
    let expected = [("dies", Some(Failure::Failed)), ("waits", None), ("comes later", None)];
    assert_eq!(ends, expected.map(|(name, failure)| (name.to_string(), failure)));
    installer.stop();
}

#[test]
fn a_job_that_ends_the_thread_leaves_no_spool() {
    let (installer, state, fs) = installer_in("worker-spool").unwrap();
    let slot = installer.reserve().unwrap();
    let spool = installer.queue_file("dies.cia");
    card::ensure_dirs(fs.as_ref(), QUEUE).unwrap();
    card::write_whole(fs.as_ref(), &spool, b"package").unwrap();
    installer
        .queue_errand("dies.cia", Versions::default(), None, Box::new(Calls(|| panic!("an install dies"))))
        .unwrap();
    // An upload's spool, but for what runs it.
    let mut queue = installer.queue.locked();
    let job = queue.jobs.back_mut().unwrap();
    (job.origin, job.path) = (Origin::Spool, spool.clone());
    drop(queue);
    assert!(fs.stat(&spool).is_ok());
    drop(slot);
    settled(&state);
    // The next job runs once this one is let go.
    installer.queue_errand("comes later", Versions::default(), None, Box::new(Calls(|| {}))).unwrap();
    settled(&state);
    assert_eq!(state.finished_installs().len(), 2);
    assert!(fs.stat(&spool).is_err(), "the package stays on the card, unlisted");
    installer.stop();
}
