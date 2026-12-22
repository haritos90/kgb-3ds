//! The queue's thread, ended early by a job.

use super::super::errand::{Errand, Turn};
use super::*;

struct Calls(fn());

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
    installer.queue_errand("dies", Versions::default(), Box::new(Calls(|| panic!("an errand dies")))).unwrap();
    installer.queue_errand("waits", Versions::default(), Box::new(Calls(|| {}))).unwrap();
    drop(slot);
    settled(&state);
    installer.queue_errand("comes later", Versions::default(), Box::new(Calls(|| {}))).unwrap();
    settled(&state);
    let ends = state.finished_installs().into_iter().map(|install| (install.name, install.failure));
    let ends: Vec<_> = ends.map(|(name, fault)| (name, fault.map(|fault| fault.failure))).collect();
    let expected = [("dies", Some(Failure::Failed)), ("waits", None), ("comes later", None)];
    assert_eq!(ends, expected.map(|(name, failure)| (name.to_string(), failure)));
    installer.stop();
}
