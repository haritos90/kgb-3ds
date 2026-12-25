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
        let asked = app.plat.io().buffers();
        if app.plat.take_relisten() && app.server.as_ref().is_some_and(|server| server.buffers() != asked) {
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
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use server::card::dirs;
    use server::host::HostSystem;
    use server::net::Server;
    use server::platform::{Fs, Pacing};
    use server::state::{Job, JobEnd, Kind, Reach, Subject};

    use super::*;
    use crate::tests::{Bench, Fake, ReadOnly, answered, card as empty_card};
    use crate::whole::FsExt;

    /// What the measured sockets ask for.
    const MEASURED: (u32, u32) = (MEASURED_IO.receive_buffer, MEASURED_IO.send_buffer);

    /// One start of the app.
    struct Run {
        bench: Bench,
        proof: Proof,
        /// No listener gets buffer sizes.
        is_refused: bool,
    }

    impl Run {
        fn new(name: &str) -> Run {
            Run::on(empty_card(name), &answered())
        }

        fn on(sd: Arc<dyn Fs>, settings: &Settings) -> Run {
            Run::of(Bench::on_card(sd, settings, Fake::new()))
        }

        fn of(bench: Bench) -> Run {
            bench.hold_clock();
            let proof = Proof::begin(&bench.app);
            let mut run = Run { bench, proof, is_refused: false };
            run.listen();
            run
        }

        /// Opens the listener the pacing in force asks for.
        fn listen(&mut self) {
            self.listen_with(self.io());
        }

        fn listen_with(&mut self, io: Io) {
            let mut system = HostSystem::default();
            system.fail_sizes = self.is_refused.into();
            system.set_io(io);
            let app = &mut self.bench.app;
            let installer = app.installer().unwrap();
            let server = Server::start(Arc::new(system), app.storages.clone(), app.state.clone(), installer, 0);
            app.server = Some(server.unwrap());
        }

        fn server(&self) -> &Server {
            self.bench.app.server.as_ref().unwrap()
        }

        /// Closes the listener, unseen until the next poll.
        fn close(&mut self) {
            self.bench.app.server = None;
        }

        /// A client asks something.
        fn ask(&self) {
            self.bench.app.state.note_heard(self.server().buffers());
        }

        /// The device `number` stays connected and silent.
        fn stay_silent(&mut self, number: u8) {
            self.server().silence().note([192, 168, 1, number].into(), self.bench.app.state.now());
            self.poll();
        }

        /// Time goes by, and nobody connects.
        fn wait(&mut self, passed: Duration) {
            let state = &self.bench.app.state;
            state.hold_clock(Some(state.now() + passed));
            self.poll();
        }

        /// Somebody sets the pacing by hand.
        fn set(&mut self, io: Io) {
            self.bench.fake.set_io(io);
            self.poll();
            assert!(self.bench.app.server.is_none(), "new sizes need a new listener");
            self.listen();
        }

        /// Two devices stay silent, which is enough.
        fn fall_silent(&mut self) {
            [20, 21].into_iter().for_each(|number| self.stay_silent(number));
        }

        fn poll(&mut self) {
            let app = &mut self.bench.app;
            let now = app.state.now();
            self.proof.follow(app, now);
        }

        fn io(&self) -> Io {
            self.bench.fake.io()
        }

        /// How many log lines start with `words`.
        fn told(&self, words: &str) -> usize {
            let is_it = |text: &str| text.starts_with(words);
            self.bench.app.state.with_log_since(0, |fresh| {
                fresh.lines.filter(|line| is_it(&line.text(ui::Language::DEFAULT.locale()))).count()
            })
        }

        /// The pacing, and how many fallbacks the log tells.
        fn outcome(&self) -> (Io, usize) {
            (self.io(), self.told("USE plain sockets"))
        }
    }

    #[test]
    fn plain_sockets_ask_for_no_buffer_and_need_a_new_listener() {
        assert_eq!((plain_io().receive_bytes(), plain_io().send_bytes()), (0, 0));
        assert!(plain_io().relistens(&MEASURED_IO));
    }

    #[test]
    fn a_second_silent_device_brings_plain_sockets_for_the_run() {
        let mut run = Run::new("trial-silent");
        for _ in 0..8 {
            run.stay_silent(20);
        }
        assert_eq!(run.outcome(), (MEASURED_IO, 0), "one device may just be idle");
        run.stay_silent(21);
        assert_eq!(run.outcome(), (plain_io(), 1));
        let app = &run.bench.app;
        assert!(app.server.is_none() && app.note == Note::SocketSizeChanged, "the sized listener is closed at once");
        run.poll();
        run.listen();
        assert_eq!(run.server().buffers(), (0, 0));
        run.fall_silent();
        assert_eq!(run.outcome(), (plain_io(), 1), "for the rest of the run");
    }

    #[test]
    fn a_client_heard_on_plain_sockets_never_brings_the_sized_ones_back() {
        let mut run = Run::new("trial-plain-heard");
        run.fall_silent();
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
        run.fall_silent();
        assert_eq!(run.outcome(), (MEASURED_IO, 0));
        run.close();
        run.listen();
        run.fall_silent();
        assert_eq!(run.outcome(), (MEASURED_IO, 0), "over its listeners too");
    }

    #[test]
    fn a_client_heard_with_the_second_silent_device_is_in_time() {
        let mut run = Run::new("trial-in-time");
        run.stay_silent(20);
        run.ask();
        run.stay_silent(21);
        assert_eq!(run.outcome(), (MEASURED_IO, 0));
    }

    #[test]
    fn silence_is_forgotten_with_its_listener() {
        let mut run = Run::new("trial-listeners");
        for number in 20..24 {
            run.stay_silent(number);
            run.close();
            run.listen();
        }
        run.poll();
        assert_eq!(run.outcome(), (MEASURED_IO, 0));
    }

    #[test]
    fn a_silent_device_is_forgotten_after_some_minutes() {
        let mut run = Run::new("trial-lapse");
        run.stay_silent(20);
        run.wait(Duration::from_mins(4));
        run.stay_silent(21);
        assert_eq!(run.outcome(), (MEASURED_IO, 0), "nobody else was there lately");
        run.wait(Duration::from_mins(2));
        run.stay_silent(20);
        assert_eq!(run.outcome(), (plain_io(), 1));
    }

    #[test]
    fn a_job_that_outlasts_the_silence_changes_nothing_as_it_ends() {
        let mut run = Run::new("trial-long-job");
        let active = run.bench.app.state.begin(Job::new(Kind::Install, Subject::Items(1)), 1, Reach::Anywhere);
        run.fall_silent();
        run.wait(Duration::from_hours(1));
        active.end(JobEnd::Done);
        run.poll();
        assert_eq!(run.outcome(), (MEASURED_IO, 0));
    }

    #[test]
    fn the_start_after_a_fallback_is_sized_again() {
        let sd = empty_card("trial-next-start");
        for start in 1..=3 {
            let mut run = Run::on(sd.clone(), &answered());
            assert_eq!((run.outcome(), run.server().buffers()), ((MEASURED_IO, 0), MEASURED), "start {start}");
            run.fall_silent();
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
                run.fall_silent();
                assert_eq!(run.outcome(), (plain_io(), 1), "{path} {}", kept.len());
                assert!(sd.stat(path).is_err(), "{path} {}", kept.len());
            }
        }
    }

    #[test]
    fn a_verdict_that_cannot_be_removed_is_told_and_goes_at_a_later_start() {
        let name = "trial-stuck-verdict";
        let sd = empty_card(name);
        let start = |bench: Bench| Run { proof: Proof::begin(&bench.app), bench, is_refused: false };
        let bench = || Bench::on_card(sd.clone(), &answered(), Fake::new());
        let is_stuck = |bench: Bench, line: &str| {
            let run = start(bench);
            assert!(run.told(line) > 0, "{line}");
            assert_eq!(run.outcome(), (MEASURED_IO, 0), "{line}");
            assert!(sd.stat(NET_FILE).is_ok(), "{line}");
        };
        let mut read_only = bench();
        sd.write_all(NET_FILE, b"bad").unwrap();
        read_only.app.sd = ReadOnly::card(name);
        is_stuck(read_only, "REMOVE /3ds/kgb/net-v1: ");
        let crowded = bench();
        crowded.fake.is_full.store(true, Ordering::Relaxed);
        is_stuck(crowded, "START keep: ");
        let run = start(bench());
        assert!(sd.stat(NET_FILE).is_err());
        assert_eq!(run.told("REMOVE ") + run.told("START "), 0);
    }

    #[test]
    fn a_client_heard_as_the_listener_closed_or_before_it_was_seen_proves_it() {
        for is_seen in [true, false] {
            let mut run = Run::new("trial-heard-closing");
            if is_seen {
                run.poll();
            }
            run.ask();
            run.close();
            run.poll();
            run.listen();
            run.fall_silent();
            assert_eq!(run.outcome(), (MEASURED_IO, 0), "seen {is_seen}");
        }
    }

    #[test]
    fn a_plain_listener_between_two_sized_ones_proves_and_disproves_nothing() {
        for (is_proven, outcome) in [(true, (MEASURED_IO, 0)), (false, (plain_io(), 1))] {
            let mut run = Run::new("trial-refused");
            if is_proven {
                run.ask();
            }
            run.close();
            // Sized buffers may be refused once, and be had later.
            run.listen_with(plain_io());
            run.ask();
            run.fall_silent();
            assert_eq!(run.outcome(), (MEASURED_IO, 0), "proven {is_proven}");
            run.close();
            run.listen();
            run.fall_silent();
            assert_eq!(run.outcome(), outcome, "proven {is_proven}");
        }
    }

    #[test]
    fn a_refused_listener_is_paced_as_plain_until_one_gets_its_sizes() {
        let mut run = Run::new("trial-refused-pacing");
        assert_eq!(run.bench.app.io(), MEASURED_IO);
        run.close();
        run.is_refused = true;
        run.listen();
        run.poll();
        assert_eq!((run.bench.app.io(), run.outcome()), (plain_io(), (MEASURED_IO, 0)));
        // The pacing in force, picked by hand, restarts nothing.
        run.bench.fake.set_io(run.bench.app.io());
        run.poll();
        assert!(run.bench.app.server.is_some());
        let sized = Io { read_pause_ms: 4, ..MEASURED_IO };
        run.bench.fake.set_io(sized);
        assert_eq!(run.bench.app.io(), sized, "sizes just picked are not refused yet");
        run.poll();
        assert!(run.bench.app.server.is_none(), "they need a new listener");
        run.is_refused = false;
        run.listen();
        assert_eq!(run.bench.app.io(), sized);
    }

    #[test]
    fn a_running_job_ends_before_the_listener_is_given_up() {
        let mut run = Run::new("trial-job");
        let job = Job::new(Kind::Install, Subject::Items(1));
        let active = run.bench.app.state.begin(job, 1, Reach::Anywhere);
        run.fall_silent();
        assert_eq!(run.outcome(), (MEASURED_IO, 0));
        assert!(run.bench.app.server.is_some());
        active.end(JobEnd::Done);
        run.poll();
        assert_eq!(run.outcome(), (plain_io(), 1));
    }

    #[test]
    fn sizes_set_by_hand_are_judged_anew() {
        let mut run = Run::new("trial-by-hand");
        let smaller = Io { receive_buffer: 0x4000, ..MEASURED_IO };
        run.stay_silent(20);
        run.ask();
        run.poll();
        run.set(smaller);
        run.stay_silent(21);
        assert_eq!(run.outcome(), (smaller, 0), "silence on other sizes is forgotten");
        run.stay_silent(22);
        assert_eq!(run.outcome(), (plain_io(), 1), "unproven sizes after proven ones");
        run.listen();
        run.set(smaller);
        run.fall_silent();
        assert_eq!(run.outcome(), (plain_io(), 2), "sized again after a fallback");
        run.listen();
        run.set(MEASURED_IO);
        run.fall_silent();
        assert_eq!(run.outcome(), (MEASURED_IO, 2), "the sizes heard before stay proven");
        run.bench.app.update_settings(|settings| settings.is_debug = true);
        run.poll();
        assert_eq!(run.outcome(), (MEASURED_IO, 2), "and end the fallback");
    }

    #[test]
    fn sizes_stay_proven_though_others_were_heard_since() {
        let mut run = Run::new("trial-both-heard");
        run.ask();
        run.set(Io { receive_buffer: 0x4000, ..MEASURED_IO });
        run.ask();
        run.set(MEASURED_IO);
        run.fall_silent();
        assert_eq!(run.outcome(), (MEASURED_IO, 0));
    }

    #[test]
    fn a_debug_trial_of_plain_sockets_is_not_judged() {
        let io = Io { is_fallback: false, ..plain_io() };
        let mut run = Run::on(empty_card("trial-debug-plain"), &Settings { is_debug: true, io, ..answered() });
        run.fall_silent();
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
        run.fall_silent();
        assert_eq!([false, true].map(|is_debug| turn(&mut run, is_debug)), [plain_io(); 2]);
    }
}
