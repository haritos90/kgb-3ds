//! Whether sized socket buffers work in this run.

use std::io::ErrorKind;
use std::time::Instant;

use server::card;
use server::config::Settings;
use server::net::Server;
use server::platform::{Io, MEASURED_IO, Worker};
use server::state::Note as LogNote;
use server::storage::NET_FILE;

use crate::app::App;
use crate::note::Note;

/// The pacing for plain 8 KiB sockets.
fn plain_io() -> Io {
    MEASURED_IO.plain()
}

/// Removes the verdict earlier versions kept, off this thread.
fn drop_kept_verdict(app: &App) {
    let (sd, state) = (app.sd.clone(), app.state.clone());
    let job = move || {
        let parts = card::part_paths(NET_FILE).map(|path| sd.remove_file(&path));
        let removed = parts.into_iter().chain([card::remove_kept(sd.as_ref(), NET_FILE)]);
        for error in removed.filter_map(Result::err).filter(|error| error.kind() != ErrorKind::NotFound) {
            state.log(LogNote::remove_failed(NET_FILE, &error));
        }
    };
    if let Err(error) = app.plat.spawn(Worker::Keep, Box::new(job)) {
        app.state.log(LogNote::worker_not_started(Worker::Keep.as_str(), &error));
    }
}

/// Follows sized sockets until a client proves them.
pub struct Proof {
    /// Sized sockets brought nothing, and none did since.
    is_plain: bool,
    /// Debug is on, so kept trial pacing is in force.
    is_trying: bool,
}

impl Proof {
    /// Every run starts sized, whatever became of the last.
    pub fn begin(app: &App) -> Proof {
        let settings = app.state.settings();
        let proof = Proof { is_plain: false, is_trying: settings.is_debug };
        app.plat.set_io(proof.pacing(&settings));
        // No listener is open yet: the first gets these sizes.
        app.plat.take_relisten();
        drop_kept_verdict(app);
        proof
    }

    /// Judges the listener; sizes that changed open a new one.
    pub fn follow(&mut self, app: &mut App, now: Instant) {
        self.follow_debug(app);
        self.judge(app);
        let Some(buffers) = app.server.as_ref().map(Server::buffers) else { return };
        // Taken first: sizes set from here on raise it again.
        if app.plat.take_relisten() && app.plat.io().buffers() != buffers {
            app.restart(Note::SocketSizeChanged, now);
        }
    }

    /// Kept trial pacing holds only while debug is on.
    fn follow_debug(&mut self, app: &App) {
        let settings = app.state.settings();
        if settings.is_debug != self.is_trying {
            self.is_trying = settings.is_debug;
            app.plat.set_io(self.pacing(&settings));
        }
    }

    /// Plain once given up, kept while trying, else measured.
    fn pacing(&self, settings: &Settings) -> Io {
        match (self.is_plain, self.is_trying) {
            (true, _) => plain_io(),
            (false, true) => settings.io,
            (false, false) => MEASURED_IO,
        }
    }

    /// Asks for plain sockets once two devices stayed silent.
    fn judge(&mut self, app: &App) {
        let Some(server) = app.server.as_ref().filter(|server| server.buffers() != (0, 0)) else { return };
        if app.state.has_heard(server.buffers()) {
            self.is_plain = false;
        } else if server.silence().is_shared(app.state.now()) && app.state.transfer_count() == 0 {
            self.is_plain = true;
            app.plat.set_io(plain_io());
            app.state.log(LogNote::plain_sockets());
        }
    }
}

#[cfg(test)]
mod tests;
