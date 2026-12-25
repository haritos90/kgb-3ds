//! Whether sized socket buffers work in this run.

use std::io::ErrorKind;
use std::time::Instant;

use server::card;
use server::config::Settings;
use server::platform::{Io, MEASURED_IO, Worker};
use server::state::Note as LogNote;
use server::storage::NET_FILE;

use crate::app::App;
use crate::note::Note;

/// A browser may hold one connection open unused.
const SILENT_CLIENTS: u32 = 2;

/// The pacing for plain 8 KiB sockets.
fn plain_io() -> Io {
    let sizes = Io { socket: 0, receive_buffer: 0, send_buffer: 0, is_fallback: true, ..MEASURED_IO };
    Io { read_max: 0x20000, write_max: 0x20000, read_pause_ms: 0, write_pause_ms: 0, ..sizes }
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

/// Which sockets this run listens with, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sockets {
    /// Sized; no client was heard through them yet.
    Untried,
    /// Sized so; a client was heard through them.
    Proven((u32, u32)),
    /// Plain: clients of the sized ones stayed silent.
    Plain,
}

/// Follows sized sockets until a client proves them.
pub struct Proof {
    sockets: Sockets,
    /// Debug is on, so kept trial pacing is in force.
    is_trying: bool,
    /// Clients of sized sockets that stayed silent.
    unheard: u32,
}

impl Proof {
    /// Every run starts sized, whatever became of the last.
    pub fn begin(app: &App) -> Proof {
        let settings = app.state.settings();
        let proof = Proof { sockets: Sockets::Untried, is_trying: settings.is_debug, unheard: 0 };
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
        if app.plat.take_relisten() && app.server.is_some() {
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
        match (self.sockets, self.is_trying) {
            (Sockets::Plain, _) => plain_io(),
            (Sockets::Untried | Sockets::Proven(_), true) => settings.io,
            (Sockets::Untried | Sockets::Proven(_), false) => MEASURED_IO,
        }
    }

    /// Asks for plain sockets once enough clients stayed silent.
    fn judge(&mut self, app: &App) {
        // Kept until a server tells which sockets they used.
        let Some(server) = &app.server else { return };
        let (has_heard, unheard) = (app.state.take_heard(), app.state.take_unheard());
        let buffers = server.buffers();
        if buffers == (0, 0) || self.sockets == Sockets::Proven(buffers) {
            return;
        }
        self.unheard += unheard;
        if has_heard {
            (self.sockets, self.unheard) = (Sockets::Proven(buffers), 0);
        } else if self.unheard >= SILENT_CLIENTS && app.state.transfer_count() == 0 {
            (self.sockets, self.unheard) = (Sockets::Plain, 0);
            app.plat.set_io(plain_io());
            app.state.log(LogNote::plain_sockets());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use server::card::dirs;
    use server::host::HostSystem;
    use server::net::Server;
    use server::platform::{Fs, Pacing};
    use server::state::{Job, JobEnd, Kind, Reach, Subject};

    use super::*;
    use crate::tests::{Bench, Fake, answered, card as empty_card};
    use crate::whole::FsExt;

    /// One start of the app.
    struct Run {
        bench: Bench,
        proof: Proof,
    }

    impl Run {
        fn new(name: &str) -> Run {
            Run::on(empty_card(name), &answered())
        }

        fn on(sd: Arc<dyn Fs>, settings: &Settings) -> Run {
            let bench = Bench::on_card(sd, settings, Fake::new());
            let proof = Proof::begin(&bench.app);
            let mut run = Run { bench, proof };
            run.listen();
            run
        }

        /// Opens the listener the pacing in force asks for.
        fn listen(&mut self) {
            self.listen_with(self.io());
        }

        fn listen_with(&mut self, io: Io) {
            let system = HostSystem::default();
            system.set_io(io);
            let app = &mut self.bench.app;
            let installer = app.installer().unwrap();
            let server = Server::start(Arc::new(system), app.storages.clone(), app.state.clone(), installer, 0);
            app.server = Some(server.unwrap());
        }

        /// Closes the listener, unseen until the next poll.
        fn close(&mut self) {
            self.bench.app.server = None;
        }

        /// A client asks something.
        fn ask(&self) {
            self.bench.app.state.note_heard();
        }

        /// Clients stay connected and silent, one a poll.
        fn stay_silent(&mut self, clients: u32) {
            for _ in 0..clients {
                self.bench.app.state.note_unheard();
                self.poll();
            }
        }

        fn poll(&mut self) {
            let app = &mut self.bench.app;
            let now = app.state.now();
            self.proof.follow(app, now);
        }

        fn io(&self) -> Io {
            self.bench.fake.io()
        }

        /// The pacing, and how many fallbacks the log tells.
        fn outcome(&self) -> (Io, usize) {
            let is_plain = |text: &str| text.starts_with("USE plain sockets");
            let count = self.bench.app.state.with_log_since(0, |fresh| {
                fresh.lines.filter(|line| is_plain(&line.text(ui::Language::DEFAULT.locale()))).count()
            });
            (self.io(), count)
        }
    }

    #[test]
    fn plain_sockets_ask_for_no_buffer_and_need_a_new_listener() {
        assert_eq!((plain_io().receive_bytes(), plain_io().send_bytes()), (0, 0));
        assert!(plain_io().relistens(&MEASURED_IO));
    }

    #[test]
    fn the_second_silent_client_brings_plain_sockets_for_the_run() {
        let mut run = Run::new("trial-silent");
        run.stay_silent(1);
        run.poll();
        assert_eq!(run.outcome(), (MEASURED_IO, 0), "one client may just be idle");
        run.stay_silent(1);
        assert_eq!(run.outcome(), (plain_io(), 1));
        let app = &run.bench.app;
        assert!(app.server.is_none() && app.note == Note::SocketSizeChanged, "the sized listener is closed at once");
        run.poll();
        run.listen();
        assert_eq!(run.bench.app.server.as_ref().unwrap().buffers(), (0, 0));
        run.stay_silent(SILENT_CLIENTS * 2);
        assert_eq!(run.outcome(), (plain_io(), 1), "for the rest of the run");
    }

    #[test]
    fn a_client_heard_on_plain_sockets_never_brings_the_sized_ones_back() {
        let mut run = Run::new("trial-plain-heard");
        run.stay_silent(SILENT_CLIENTS);
        run.listen();
        run.ask();
        run.poll();
        for is_debug in [true, false] {
            run.bench.app.update_settings(|settings| settings.is_debug = is_debug);
            run.poll();
            assert_eq!(run.outcome(), (plain_io(), 1), "debug {is_debug}");
        }
    }

    #[test]
    fn a_client_heard_first_keeps_the_sized_sockets_for_the_run() {
        let mut run = Run::new("trial-heard");
        run.ask();
        run.poll();
        run.stay_silent(SILENT_CLIENTS * 2);
        assert_eq!(run.outcome(), (MEASURED_IO, 0));
    }

    #[test]
    fn a_client_heard_with_the_last_silent_one_is_in_time() {
        let mut run = Run::new("trial-in-time");
        run.stay_silent(1);
        run.ask();
        run.stay_silent(SILENT_CLIENTS * 2);
        assert_eq!(run.outcome(), (MEASURED_IO, 0));
    }

    #[test]
    fn silent_clients_add_up_over_the_listeners_of_a_run() {
        let mut run = Run::new("trial-listeners");
        run.stay_silent(1);
        run.close();
        run.poll();
        run.listen();
        run.stay_silent(1);
        assert_eq!(run.outcome(), (plain_io(), 1));
    }

    #[test]
    fn the_start_after_a_fallback_is_sized_again() {
        let sd = empty_card("trial-next-start");
        for start in 1..=3 {
            let mut run = Run::on(sd.clone(), &answered());
            assert_eq!(run.outcome(), (MEASURED_IO, 0), "start {start}");
            assert_ne!(run.bench.app.server.as_ref().unwrap().buffers(), (0, 0), "start {start}");
            run.stay_silent(SILENT_CLIENTS);
            assert_eq!(run.outcome(), (plain_io(), 1), "start {start}");
        }
    }

    #[test]
    fn a_verdict_kept_by_an_earlier_version_changes_nothing_and_goes() {
        let sd = empty_card("trial-kept-verdict");
        sd.mkdirs(dirs::APP).unwrap();
        for kept in [b"bad".as_slice(), b"ok", b"1", b"2", b"99", b"", &[0xFF; 1024]] {
            let [part, old_part] = card::part_paths(NET_FILE);
            for path in [NET_FILE, &card::aside_path(NET_FILE), &part, &old_part] {
                sd.write_all(path, kept).unwrap();
                let mut run = Run::on(sd.clone(), &answered());
                assert_eq!(run.outcome(), (MEASURED_IO, 0), "{path} {}", kept.len());
                run.stay_silent(SILENT_CLIENTS);
                assert_eq!(run.outcome(), (plain_io(), 1), "{path} {}", kept.len());
                assert!(sd.stat(path).is_err(), "{path} {}", kept.len());
            }
        }
    }

    #[test]
    fn a_client_heard_as_the_listener_closed_still_proves_it() {
        let mut run = Run::new("trial-heard-closing");
        run.poll();
        run.ask();
        run.close();
        run.poll();
        run.listen();
        run.stay_silent(SILENT_CLIENTS);
        assert_eq!(run.outcome(), (MEASURED_IO, 0));
    }

    #[test]
    fn a_client_heard_before_the_server_is_handed_over_counts_for_its_sockets() {
        for (listener, outcome) in [(MEASURED_IO, (MEASURED_IO, 0)), (plain_io(), (plain_io(), 1))] {
            let mut run = Run::new("trial-hand-over");
            run.close();
            run.ask();
            run.poll();
            // Sized buffers may be refused once, and be had later.
            run.listen_with(listener);
            run.poll();
            run.close();
            run.listen();
            run.stay_silent(SILENT_CLIENTS);
            assert_eq!(run.outcome(), outcome);
        }
    }

    #[test]
    fn a_running_job_ends_before_the_listener_is_given_up() {
        let mut run = Run::new("trial-job");
        let job = Job::new(Kind::Install, Subject::Items(1));
        let active = run.bench.app.state.begin(job, 1, Reach::Anywhere);
        run.stay_silent(SILENT_CLIENTS);
        assert_eq!(run.outcome(), (MEASURED_IO, 0));
        assert!(run.bench.app.server.is_some());
        active.end(JobEnd::Done);
        run.poll();
        assert_eq!(run.outcome(), (plain_io(), 1));
    }

    #[test]
    fn sizes_set_by_hand_are_judged_anew() {
        let mut run = Run::new("trial-by-hand");
        let set = |run: &mut Run, io: Io| {
            run.bench.fake.set_io(io);
            run.poll();
            assert!(run.bench.app.server.is_none(), "new sizes need a new listener");
            run.listen();
        };
        run.stay_silent(1);
        run.ask();
        run.poll();
        set(&mut run, Io { receive_buffer: 0x4000, ..MEASURED_IO });
        run.stay_silent(1);
        assert_eq!(run.outcome().1, 0, "the client before the proof is forgotten");
        run.stay_silent(1);
        assert_eq!(run.outcome(), (plain_io(), 1), "unproven sizes after proven ones");
        run.listen();
        set(&mut run, MEASURED_IO);
        run.stay_silent(SILENT_CLIENTS);
        assert_eq!(run.outcome(), (plain_io(), 2), "sized again after a fallback");
        run.listen();
        set(&mut run, MEASURED_IO);
        run.ask();
        run.poll();
        run.close();
        run.listen();
        run.stay_silent(SILENT_CLIENTS);
        assert_eq!(run.outcome(), (MEASURED_IO, 2), "the same sizes stay proven");
    }

    #[test]
    fn a_debug_trial_of_plain_sockets_is_not_judged() {
        let io = Io { is_fallback: false, ..plain_io() };
        let mut run = Run::on(empty_card("trial-debug-plain"), &Settings { is_debug: true, io, ..answered() });
        run.stay_silent(SILENT_CLIENTS);
        assert_eq!(run.outcome(), (io, 0));
    }

    #[test]
    fn kept_pacing_holds_with_debug_on_until_the_sockets_are_plain() {
        let io = Io { read_max: 0x4000, ..MEASURED_IO };
        let mut run = Run::on(empty_card("trial-debug-kept"), &Settings { io, ..answered() });
        let turn = |run: &mut Run, is_debug: bool| {
            run.bench.app.update_settings(|settings| settings.is_debug = is_debug);
            run.poll();
            run.io()
        };
        assert_eq!([true, false, true].map(|is_debug| turn(&mut run, is_debug)), [io, MEASURED_IO, io]);
        run.stay_silent(SILENT_CLIENTS);
        assert_eq!([false, true].map(|is_debug| turn(&mut run, is_debug)), [plain_io(); 2]);
    }
}
