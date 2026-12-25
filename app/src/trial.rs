//! Whether sized socket buffers work in this run.

use std::io::ErrorKind;
use std::time::{Duration, Instant};

use server::card;
use server::config::Settings;
use server::platform::{Io, MEASURED_IO, Worker};
use server::state::Note as LogNote;
use server::storage::NET_FILE;

use crate::app::App;
use crate::note::Note;
use crate::period::{POLL, UNHEARD_MOST};

/// The pacing for plain 8 KiB sockets.
fn plain_io() -> Io {
    let sizes = Io { socket: 0, receive_buffer: 0, send_buffer: 0, ..MEASURED_IO };
    Io { read_max: 0x20000, write_max: 0x20000, read_pause_ms: 0, write_pause_ms: 0, ..sizes }
}

/// Removes the verdict earlier versions kept, off this thread.
fn drop_kept_verdict(app: &App) {
    let (sd, state) = (app.sd.clone(), app.state.clone());
    let job = move || match card::remove_kept(sd.as_ref(), NET_FILE) {
        Err(error) if error.kind() != ErrorKind::NotFound => state.log(LogNote::remove_failed(NET_FILE, &error)),
        Ok(()) | Err(_) => {}
    };
    if let Err(error) = app.plat.spawn(Worker::Keep, Box::new(job)) {
        app.state.log(LogNote::worker_not_started(Worker::Keep.as_str(), &error));
    }
}

/// Which sockets this run listens with, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sockets {
    /// Sized; no request came through them yet.
    Untried,
    /// Sized; a request came, so they stay.
    Proven,
    /// Plain: the sized ones let no request through.
    Plain,
}

/// How long a connected client has gone unheard.
struct Silence {
    length: Duration,
    /// The poll that counted last.
    counted: Instant,
}

/// Follows sized sockets until a request proves them.
pub struct Proof {
    sockets: Sockets,
    /// Whether the last listener got sized buffers.
    is_sized: bool,
    /// Debug is on, so kept trial pacing is in force.
    is_trying: bool,
    /// Counted from the listener's first client on.
    silence: Option<Silence>,
}

impl Proof {
    /// Every run starts sized, whatever became of the last.
    pub fn begin(app: &App) -> Proof {
        let settings = app.state.settings();
        let proof = Proof { sockets: Sockets::Untried, is_sized: false, is_trying: settings.is_debug, silence: None };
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
            (Sockets::Untried | Sockets::Proven, true) => settings.io,
            (Sockets::Untried | Sockets::Proven, false) => MEASURED_IO,
        }
    }

    /// Asks for plain sockets once a client stays unheard.
    fn judge(&mut self, app: &App) {
        // Taken at every poll, so none counts for another listener.
        let (has_accepted, has_heard) = (app.state.take_accepted(), app.state.take_heard());
        if let Some(server) = &app.server {
            self.is_sized = server.is_sized();
        }
        if self.sockets != Sockets::Untried || !self.is_sized {
            return;
        }
        if has_heard {
            self.sockets = Sockets::Proven;
        } else if app.server.is_none() {
            self.silence = None;
        } else if self.is_silent(has_accepted, app.state.now()) {
            self.sockets = Sockets::Plain;
            app.plat.set_io(plain_io());
            app.state.log(LogNote::plain_sockets());
        }
    }

    /// Whether a client has gone unheard for too long.
    fn is_silent(&mut self, has_accepted: bool, now: Instant) -> bool {
        let Some(silence) = &mut self.silence else {
            self.silence = has_accepted.then_some(Silence { length: Duration::ZERO, counted: now });
            return false;
        };
        // Time behind HOME passes without polls and counts as one.
        silence.length += now.saturating_duration_since(silence.counted).min(POLL);
        silence.counted = now;
        silence.length >= UNHEARD_MOST
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use server::card::dirs;
    use server::host::HostSystem;
    use server::net::Server;
    use server::platform::{Fs, Pacing};

    use super::*;
    use crate::tests::{Bench, Fake, answered, card as empty_card};
    use crate::whole::FsExt;

    /// Long past every limit here.
    const MANY: u32 = 60;

    /// One start of the app, its clock held between polls.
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
            bench.hold_clock();
            let proof = Proof::begin(&bench.app);
            let mut run = Run { bench, proof };
            run.listen();
            run
        }

        /// Opens the listener the pacing in force asks for.
        fn listen(&mut self) {
            let system = HostSystem::default();
            system.set_io(self.io());
            let app = &mut self.bench.app;
            let installer = app.installer().unwrap();
            let server = Server::start(Arc::new(system), app.storages.clone(), app.state.clone(), installer, 0);
            app.server = Some(server.unwrap());
        }

        /// Closes the listener, unseen until the next poll.
        fn close(&mut self) {
            self.bench.app.server = None;
        }

        fn connect(&self) {
            self.bench.app.state.note_accepted();
        }

        fn ask(&self) {
            self.bench.app.state.note_heard();
        }

        fn poll_after(&mut self, pause: Duration) {
            let app = &mut self.bench.app;
            let now = app.state.now() + pause;
            app.state.hold_clock(Some(now));
            self.proof.follow(app, now);
        }

        fn poll(&mut self, times: u32) {
            (0..times).for_each(|_| self.poll_after(POLL));
        }

        fn io(&self) -> Io {
            self.bench.fake.io()
        }

        /// How often the log says the sockets became plain.
        fn fallbacks(&self) -> usize {
            let is_plain = |text: &str| text.starts_with("USE plain sockets");
            self.bench.app.state.with_log_since(0, |fresh| {
                fresh.lines.filter(|line| is_plain(&line.text(ui::Language::DEFAULT.locale()))).count()
            })
        }
    }

    /// The polls a silent client gets before the fallback.
    fn patience() -> u32 {
        (UNHEARD_MOST.as_secs() / POLL.as_secs()) as u32
    }

    #[test]
    fn plain_sockets_ask_for_no_buffer_and_need_a_new_listener() {
        assert_eq!((plain_io().receive_bytes(), plain_io().send_bytes()), (0, 0));
        assert!(plain_io().relistens(&MEASURED_IO));
    }

    #[test]
    fn a_client_heard_at_once_keeps_the_sized_sockets_for_the_run() {
        let mut run = Run::new("trial-heard");
        run.connect();
        run.ask();
        run.poll(1);
        // A later client that says nothing changes no more.
        run.connect();
        run.poll(MANY);
        assert_eq!((run.io(), run.fallbacks()), (MEASURED_IO, 0));
    }

    #[test]
    fn a_silent_client_brings_plain_sockets_at_the_limit_and_not_before() {
        let mut run = Run::new("trial-silent");
        run.poll(MANY);
        assert_eq!(run.io(), MEASURED_IO, "nobody connected");
        run.connect();
        run.poll(patience());
        assert_eq!((run.io(), run.fallbacks()), (MEASURED_IO, 0), "before the limit");
        run.poll(1);
        assert_eq!((run.io(), run.fallbacks()), (plain_io(), 1), "at the limit");
        let app = &run.bench.app;
        assert!(app.server.is_none() && app.note == Note::SocketSizeChanged, "the sized listener is closed at once");
        run.poll(1);
        run.listen();
        assert!(!run.bench.app.server.as_ref().unwrap().is_sized());
        run.connect();
        run.poll(MANY);
        assert_eq!((run.io(), run.fallbacks()), (plain_io(), 1), "for the rest of the run");
    }

    #[test]
    fn a_request_just_before_the_limit_is_in_time() {
        let mut run = Run::new("trial-in-time");
        run.connect();
        run.poll(patience());
        run.ask();
        run.poll(MANY);
        assert_eq!((run.io(), run.fallbacks()), (MEASURED_IO, 0));
    }

    #[test]
    fn the_start_after_a_fallback_is_sized_again() {
        let sd = empty_card("trial-next-start");
        for start in 1..=3 {
            let mut run = Run::on(sd.clone(), &answered());
            assert_eq!(run.io(), MEASURED_IO, "start {start}");
            assert!(run.bench.app.server.as_ref().unwrap().is_sized(), "start {start}");
            run.connect();
            run.poll(MANY);
            assert_eq!(run.io(), plain_io(), "start {start}");
        }
    }

    #[test]
    fn a_verdict_kept_by_an_earlier_version_changes_nothing_and_goes() {
        let sd = empty_card("trial-kept-verdict");
        sd.mkdirs(dirs::APP).unwrap();
        for kept in [b"bad".as_slice(), b"ok", b"1", b"2", b"99", b"", &[0xFF; 1024]] {
            for path in [NET_FILE, &card::aside_path(NET_FILE)] {
                sd.write_all(path, kept).unwrap();
                let mut run = Run::on(sd.clone(), &answered());
                assert_eq!((run.io(), run.fallbacks()), (MEASURED_IO, 0), "{path} {}", kept.len());
                run.connect();
                run.poll(MANY);
                assert_eq!(run.io(), plain_io(), "{path} {}", kept.len());
                assert!(sd.stat(path).is_err(), "{path} {}", kept.len());
            }
        }
    }

    #[test]
    fn a_client_counts_only_while_its_listener_is_open() {
        let mut run = Run::new("trial-closed");
        run.connect();
        run.poll(patience());
        run.close();
        run.poll(1);
        run.listen();
        run.poll(MANY);
        assert_eq!(run.io(), MEASURED_IO, "counted before the close");
        run.connect();
        run.close();
        run.poll(1);
        run.listen();
        run.poll(MANY);
        assert_eq!(run.io(), MEASURED_IO, "connected as it closed");
    }

    #[test]
    fn a_request_heard_as_the_listener_closed_still_proves_it() {
        let mut run = Run::new("trial-heard-closing");
        run.connect();
        run.poll(1);
        run.ask();
        run.close();
        run.poll(1);
        run.listen();
        run.connect();
        run.poll(MANY);
        assert_eq!(run.io(), MEASURED_IO);
    }

    #[test]
    fn time_without_polls_counts_as_one_of_them() {
        let mut run = Run::new("trial-away");
        run.connect();
        run.poll(1);
        run.poll_after(Duration::from_hours(1));
        run.poll(patience() - 2);
        assert_eq!(run.io(), MEASURED_IO, "an hour behind HOME");
        run.poll(1);
        assert_eq!(run.io(), plain_io());
    }

    #[test]
    fn a_debug_trial_of_plain_sockets_is_not_judged() {
        let io = Io { read_max: 0x4000, ..plain_io() };
        let mut run = Run::on(empty_card("trial-debug-plain"), &Settings { is_debug: true, io, ..answered() });
        run.connect();
        run.poll(MANY);
        assert_eq!((run.io(), run.fallbacks()), (io, 0));
    }

    #[test]
    fn kept_pacing_holds_with_debug_on_until_the_sockets_are_plain() {
        let io = Io { read_max: 0x4000, ..MEASURED_IO };
        let mut run = Run::on(empty_card("trial-debug-kept"), &Settings { io, ..answered() });
        let turn = |run: &mut Run, is_debug: bool| {
            run.bench.app.update_settings(|settings| settings.is_debug = is_debug);
            run.proof.follow_debug(&run.bench.app);
            run.io()
        };
        assert_eq!([true, false, true].map(|is_debug| turn(&mut run, is_debug)), [io, MEASURED_IO, io]);
        run.connect();
        run.poll(MANY);
        assert_eq!([false, true].map(|is_debug| turn(&mut run, is_debug)), [plain_io(); 2]);
    }
}
