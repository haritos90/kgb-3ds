//! The running server's pacing, and letting a stopped one go.

use std::io;
use std::sync::{Arc, Mutex};

use server::failure::Failure;
use server::lock::LockExt;
use server::net::Server;
use server::platform::{Io, Worker};
use server::state::Note as LogNote;

use super::{App, Outcome};

impl App {
    /// The pacing in force; asked for, without a server.
    pub fn io(&self) -> Io {
        self.server.as_ref().map_or_else(|| self.plat.io(), |server| self.plat.io_over(server.buffers()))
    }

    /// Has a worker wait for the threads of `server`.
    pub(super) fn let_go(&mut self, server: Server) {
        self.leaving = Some(server);
        if !self.pass_leaving() {
            let error = Failure::NoThread.io(io::ErrorKind::Other);
            self.state.log(LogNote::worker_not_started(Worker::Server.as_str(), &error));
        }
    }

    /// Hands the halted server over; false without a free worker.
    pub(super) fn pass_leaving(&mut self) -> bool {
        let Some(server) = self.leaving.take_if(|_| self.serving.is_free()) else { return true };
        let held = Arc::new(Mutex::new(Some(server)));
        let (plat, taken) = (self.plat.clone(), held.clone());
        let started = self.serving.start_as(self, Worker::Server, move || {
            let server = taken.locked().take();
            drop(server);
            plat.stay_connected(false);
            Outcome::Stopped
        });
        // A refused job drops here, where nothing may wait.
        if !started {
            self.leaving = held.locked().take();
        }
        started
    }
}
