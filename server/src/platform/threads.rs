//! Starting threads.

use std::io;

use super::Worker;

/// Where a thread runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub core: i32,
    /// Lower runs first.
    pub priority: i32,
}

pub trait Threads: Send + Sync {
    fn spawn(&self, worker: Worker, work: Box<dyn FnOnce() + Send>) -> io::Result<()>;
    /// The calling thread's core and priority, where known.
    fn placement(&self) -> Option<Placement> {
        None
    }
}
