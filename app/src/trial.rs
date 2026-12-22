//! Whether sized socket buffers work on this console.

use std::sync::{Arc, Mutex};

use server::card;
use server::config::Settings;
use server::lock::LockExt;
use server::net::Server;
use server::platform::{Io, MEASURED_IO, Worker};
use server::state::Note;
use server::storage::NET_FILE;

use crate::app::App;
use crate::nav::Lane;

/// Unanswered runs after which sized sockets are given up.
const MISSES_ALLOWED: u32 = 2;
/// More is no verdict.
const VERDICT_BYTES_MAX: u64 = 16;

/// The pacing for plain 8 KiB sockets.
fn plain_io() -> Io {
    Io { read_max: 0x20000, write_max: 0x20000, read_pause_ms: 0, write_pause_ms: 0, socket: 0, ..MEASURED_IO }
}

/// Which sockets this console gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sockets {
    /// Sized buffers, until proven bad.
    Sized,
    /// Sized buffers failed here.
    Plain,
}

/// Which verdict a background write recorded.
#[derive(Clone, Copy)]
enum Verdict {
    Done,
    Counted,
}

/// Verdict state shared with background writes.
#[derive(Clone, Copy, Default)]
struct Written {
    is_counted: bool,
    is_done: bool,
}

/// Follows sized sockets until a request proves them.
pub struct Proof {
    misses: u32,
    sockets: Sockets,
    /// Debug is on, so kept trial pacing is in force.
    is_trying: bool,
    /// Writes verdicts to the card off-thread.
    writing: Lane<()>,
    /// Serializes verdict writes and tracks completed outcomes.
    written: Arc<Mutex<Written>>,
}

impl Proof {
    /// Sets the pacing; a bad verdict means plain sockets.
    pub fn begin(app: &App) -> Proof {
        let verdict = card::read_kept(app.sd.as_ref(), NET_FILE, VERDICT_BYTES_MAX).unwrap_or_default();
        let verdict = String::from_utf8_lossy(&verdict).trim().to_string();
        let misses = verdict.parse().unwrap_or(0);
        let is_bad = verdict == "bad" || misses >= MISSES_ALLOWED;
        let settings = app.state.settings();
        let sockets = if is_bad { Sockets::Plain } else { Sockets::Sized };
        let written = Written { is_counted: false, is_done: verdict == "ok" || is_bad };
        let proof = Proof {
            misses,
            sockets,
            is_trying: settings.is_debug,
            writing: Lane::default(),
            written: Arc::new(Mutex::new(written)),
        };
        app.plat.set_io(proof.pacing(&settings));
        app.plat.clear_relisten();
        if is_bad {
            app.state.log_err(card::write_whole(app.sd.as_ref(), NET_FILE, b"bad"), Note::socket_verdict_not_saved);
            app.state.log(Note::plain_sockets());
        }
        proof
    }

    /// Kept trial pacing holds only while debug is on.
    pub fn follow_debug(&mut self, app: &App) {
        let settings = app.state.settings();
        if settings.is_debug != self.is_trying {
            self.is_trying = settings.is_debug;
            app.plat.set_io(self.pacing(&settings));
        }
    }

    /// Plain after a bad verdict, kept while trying, else measured.
    fn pacing(&self, settings: &Settings) -> Io {
        match (self.sockets, self.is_trying) {
            (Sockets::Plain, _) => plain_io(),
            (Sockets::Sized, true) => settings.io,
            (Sockets::Sized, false) => MEASURED_IO,
        }
    }

    /// Whether a verdict write is still running.
    pub fn is_settling(&self) -> bool {
        self.writing.take();
        !self.writing.is_free()
    }

    /// Records the next verdict off the screen thread.
    pub fn judge(&mut self, app: &App) {
        self.writing.take();
        if app.server.as_ref().is_some_and(Server::is_sized) {
            self.judge_sized(app);
        }
    }

    fn judge_sized(&mut self, app: &App) {
        self.writing.take();
        if !self.writing.is_free() {
            return;
        }
        let state = *self.written.locked();
        if state.is_done {
            return;
        }
        let (verdict, bytes) = if app.state.has_heard() {
            (Verdict::Done, b"ok".to_vec())
        } else if !state.is_counted && app.state.has_accepted() {
            (Verdict::Counted, (self.misses + 1).to_string().into_bytes())
        } else {
            return;
        };
        let (sd, written) = (app.sd.clone(), self.written.clone());
        self.writing.start_as(app, Worker::Keep, move || {
            let mut state = written.locked();
            let already = match verdict {
                Verdict::Done => state.is_done,
                Verdict::Counted => state.is_done || state.is_counted,
            };
            if already {
                return;
            }
            if card::write_whole(sd.as_ref(), NET_FILE, &bytes).is_ok() {
                match verdict {
                    Verdict::Done => state.is_done = true,
                    Verdict::Counted => state.is_counted = true,
                }
            }
        });
        self.writing.take();
    }

    /// Writes any remaining verdict before exit.
    pub fn finish(&mut self, app: &App) {
        if app.server.as_ref().is_some_and(Server::is_sized) {
            self.finish_sized(app);
        } else {
            drop(self.written.locked());
            self.writing.take();
        }
    }

    fn finish_sized(&mut self, app: &App) {
        {
            let mut state = self.written.locked();
            if !state.is_done {
                if app.state.has_heard() {
                    state.is_done = card::write_whole(app.sd.as_ref(), NET_FILE, b"ok").is_ok();
                } else if !state.is_counted && app.state.has_accepted() {
                    let misses = (self.misses + 1).to_string();
                    state.is_counted = card::write_whole(app.sd.as_ref(), NET_FILE, misses.as_bytes()).is_ok();
                }
            }
        }
        self.writing.take();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    use server::card::dirs;
    use server::time::Formats;

    use super::*;
    use crate::tests::{Bench, Fake, SlowFs, answered, card as fresh};
    use crate::whole::FsExt;

    fn wait_until(done: impl Fn() -> bool, what: &str) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !done() {
            assert!(Instant::now() < deadline, "{what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn setup(name: &str) -> (Arc<SlowFs>, Bench, Proof) {
        let raw = fresh(name);
        raw.mkdirs(dirs::APP).unwrap();
        answered().save(raw.as_ref(), Formats::default()).unwrap();
        let slow = SlowFs::new(raw);
        let bench = Bench::on_fake(slow.clone(), Fake::new());
        let proof = Proof::begin(&bench.app);
        bench.fake.lanes_apart.store(true, Ordering::Relaxed);
        (slow, bench, proof)
    }

    #[test]
    fn a_verdict_of_a_wrong_size_counts_as_none() {
        let sd = fresh("trial-verdict-size");
        sd.mkdirs(dirs::APP).unwrap();
        for (length, sockets) in [(3, Sockets::Plain), (0x8000, Sockets::Sized)] {
            sd.write_all(NET_FILE, format!("{:length$}", "bad").as_bytes()).unwrap();
            let proof = Proof::begin(&Bench::on(sd.clone()).app);
            assert_eq!(proof.sockets, sockets, "{length} bytes");
        }
    }

    #[test]
    fn a_verdict_a_stopped_write_set_aside_is_found() {
        let (slow, bench, _) = setup("trial-stopped-write");
        card::write_whole(slow.as_ref(), NET_FILE, b"bad").unwrap();
        bench.app.sd.rename(NET_FILE, &card::aside_path(NET_FILE)).unwrap();
        assert_eq!(Proof::begin(&bench.app).sockets, Sockets::Plain);
    }

    #[test]
    fn judge_writes_verdict_off_thread_without_blocking() {
        let (slow, bench, mut proof) = setup("trial-async-judge");
        bench.app.state.note_heard();
        slow.write_gate.close();
        let before = slow.write_gate.calls();

        proof.judge_sized(&bench.app);
        wait_until(|| slow.write_gate.calls() == before + 1, "verdict write never started");
        // Overlapping judge calls while writing do not spawn again.
        proof.judge_sized(&bench.app);
        assert_eq!(slow.write_gate.calls(), before + 1);
        assert!(proof.is_settling());

        slow.write_gate.release();
        wait_until(|| !proof.is_settling(), "verdict write never finished");
        assert!(proof.written.locked().is_done);
        assert_eq!(slow.read_all(NET_FILE).unwrap(), b"ok");
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn finish_waits_for_in_flight_counted_write_and_records_ok() {
        let (slow, bench, mut proof) = setup("trial-finish-counted");
        bench.app.state.note_accepted();
        slow.write_gate.close();
        let before = slow.write_gate.calls();

        proof.judge_sized(&bench.app);
        wait_until(|| slow.write_gate.calls() == before + 1, "counted write never started");
        bench.app.state.note_heard();

        let released = Arc::new(AtomicBool::new(false));
        let (gate_slow, gate_flag) = (slow.clone(), released.clone());
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            gate_flag.store(true, Ordering::Release);
            gate_slow.write_gate.release();
        });

        proof.finish_sized(&bench.app);
        assert!(released.load(Ordering::Acquire), "finish did not wait for counted write");
        releaser.join().unwrap();
        wait_until(|| !proof.is_settling(), "verdict worker never settled");
        assert!(proof.written.locked().is_done);
        assert_eq!(slow.write_gate.calls(), before + 2);
        assert_eq!(slow.read_all(NET_FILE).unwrap(), b"ok");
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn finish_waits_for_in_flight_done_write_before_returning() {
        let (slow, bench, mut proof) = setup("trial-finish-done");
        bench.app.state.note_heard();
        slow.write_gate.close();
        let before = slow.write_gate.calls();

        proof.judge_sized(&bench.app);
        wait_until(|| slow.write_gate.calls() == before + 1, "done write never started");

        let released = Arc::new(AtomicBool::new(false));
        let (gate_slow, gate_flag) = (slow.clone(), released.clone());
        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            gate_flag.store(true, Ordering::Release);
            gate_slow.write_gate.release();
        });

        proof.finish_sized(&bench.app);
        assert!(released.load(Ordering::Acquire), "finish returned before done write completed");
        releaser.join().unwrap();
        wait_until(|| !proof.is_settling(), "verdict worker never settled");
        assert!(proof.written.locked().is_done);
        assert_eq!(slow.write_gate.calls(), before + 1);
        assert_eq!(slow.read_all(NET_FILE).unwrap(), b"ok");
    }
}
