//! How transfers use sockets, the card queue and the clock.

use std::fmt;
use std::ops::RangeInclusive;
use std::sync::Arc;

use crate::pump::Budget;

/// The longest pause between socket calls.
pub const MAX_PAUSE_MS: u32 = 100;
/// Most bytes one socket call may ask for.
pub const MAX_CALL_BYTES: u32 = 0x10_0000;
/// The largest socket buffer that may be asked for.
pub const MAX_SOCKET_BYTES: u32 = 0xFFFF;
/// Socket buffer sizes that may be asked for.
pub const SIZED_SOCKET_BYTES: RangeInclusive<u32> = 0x2000..=MAX_SOCKET_BYTES;
/// Blocks that may wait for the card during an upload.
pub const QUEUE_BLOCKS: RangeInclusive<u32> = 1..=14;
/// The longest rest of the poller while sockets are busy.
pub const MAX_POLL_REST_US: u32 = 8000;
/// The pacing transfers start with.
pub const MEASURED_IO: Io = Io {
    read_max: 0x2_0000,
    write_max: 0x2_0000,
    read_pause_ms: 16,
    write_pause_ms: 0,
    socket: 0x8000,
    receive_buffer: 0xC000,
    send_buffer: 0x8000,
    wait: Wait::Poll,
    pause_on: PauseOn::Both,
    queue: 7,
    poll_rest_us: 1000,
    is_full_speed: false,
    is_fallback: false,
};
/// No pauses and no limits: the host stand-in's pacing.
pub const UNPACED_IO: Io =
    Io { read_max: usize::MAX, write_max: usize::MAX, read_pause_ms: 0, write_pause_ms: 0, socket: 0, ..MEASURED_IO };

/// What a socket call that finds nothing does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wait {
    /// Asks the shared poller.
    Poll,
    /// Blocks in the socket service, stalling every other call.
    Block,
}

/// Which calls pause before the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PauseOn {
    Both,
    /// Only a call that moved less than asked.
    Short,
    /// Only a call that found nothing.
    Empty,
}

impl Wait {
    pub const ALL: [Wait; 2] = [Wait::Poll, Wait::Block];

    pub fn name(self) -> &'static str {
        match self {
            Wait::Poll => "poll",
            Wait::Block => "block",
        }
    }
}

impl PauseOn {
    pub const ALL: [PauseOn; 3] = [PauseOn::Both, PauseOn::Short, PauseOn::Empty];

    pub fn name(self) -> &'static str {
        match self {
            PauseOn::Both => "both",
            PauseOn::Short => "short",
            PauseOn::Empty => "empty",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Io {
    /// Most bytes asked of one read or write call.
    pub read_max: usize,
    pub write_max: usize,
    /// Pause between calls; zero waits for readiness instead.
    pub read_pause_ms: u32,
    pub write_pause_ms: u32,
    /// Socket buffer size for new connections; zero keeps the default.
    pub socket: u32,
    /// The receive and send buffers apart; zero takes `socket`.
    pub receive_buffer: u32,
    pub send_buffer: u32,
    pub wait: Wait,
    pub pause_on: PauseOn,
    /// Blocks queued between the network and the card.
    pub queue: u32,
    /// The poller's rest while sockets are busy.
    pub poll_rest_us: u32,
    /// Keeps a New 3DS fast even while dark and idle.
    pub is_full_speed: bool,
    /// Taken after a failure, by nobody's choice.
    pub is_fallback: bool,
}

/// The words `clock=` takes: off, then on.
pub const CLOCK_WORDS: [&str; 2] = ["auto", "full"];

/// What the settings file keeps, named as the query does.
pub struct Kept<'a>(&'a Io);

impl fmt::Display for Kept<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let io = self.0;
        let (read, write) = (io.read_max.min(u32::MAX as usize), io.write_max.min(u32::MAX as usize));
        write!(f, "read={read} write={write} read_pause={} write_pause={}", io.read_pause_ms, io.write_pause_ms)?;
        write!(f, " socket={} receive={} send={}", io.socket, io.receive_buffer, io.send_buffer)
    }
}

/// As the debug query names it, `read=131072 write=…`.
impl fmt::Display for Io {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} wait={} pause_on={} queue={}", self.kept(), self.wait.name(), self.pause_on.name(), self.queue)?;
        write!(f, " rest={} clock={}", self.poll_rest_us, CLOCK_WORDS[usize::from(self.is_full_speed)])
    }
}

impl Io {
    pub fn kept(&self) -> Kept<'_> {
        Kept(self)
    }

    /// Whether one read or write may ask for `bytes`.
    pub fn is_call_size(bytes: u32) -> bool {
        (1..=MAX_CALL_BYTES).contains(&bytes)
    }

    pub fn is_pause(milliseconds: u32) -> bool {
        milliseconds <= MAX_PAUSE_MS
    }

    /// Whether `bytes` sizes a socket buffer; zero keeps the system's.
    pub fn is_socket_size(bytes: u32) -> bool {
        bytes == 0 || SIZED_SOCKET_BYTES.contains(&bytes)
    }

    pub fn is_queue(blocks: u32) -> bool {
        QUEUE_BLOCKS.contains(&blocks)
    }

    pub fn is_poll_rest(us: u32) -> bool {
        us <= MAX_POLL_REST_US
    }

    /// The receive buffer new connections get; zero is the system's.
    pub fn receive_bytes(&self) -> u32 {
        if self.receive_buffer > 0 { self.receive_buffer } else { self.socket }
    }

    pub fn send_bytes(&self) -> u32 {
        if self.send_buffer > 0 { self.send_buffer } else { self.socket }
    }

    /// The receive and send buffer asked for.
    pub fn buffers(&self) -> (u32, u32) {
        (self.receive_bytes(), self.send_bytes())
    }

    /// Whether going from `before` needs a new listener.
    pub fn relistens(&self, before: &Io) -> bool {
        self.buffers() != before.buffers()
    }

    /// This pacing for plain sockets, which need no rests.
    pub fn plain(self) -> Io {
        let Io { read_max, write_max, .. } = MEASURED_IO;
        let sizes = Io { socket: 0, receive_buffer: 0, send_buffer: 0, is_fallback: true, ..self };
        Io { read_max, write_max, read_pause_ms: 0, write_pause_ms: 0, ..sizes }
    }

    /// This pacing; the plain one if its buffers were refused.
    fn over(self, buffers: (u32, u32)) -> Io {
        let is_refused = buffers == (0, 0);
        match (self.is_fallback, is_refused) {
            _ if self.buffers() == (0, 0) => self,
            (false, false) => self,
            (false, true) => self.plain(),
            // Its calls and rests were picked for plain sockets.
            (true, false) => self.beside(self.by_choice(&MEASURED_IO)),
            (true, true) => Io { socket: 0, receive_buffer: 0, send_buffer: 0, ..self },
        }
    }

    /// `io` with what the whole console reads from this one.
    fn beside(self, io: Io) -> Io {
        Io { queue: self.queue, poll_rest_us: self.poll_rest_us, is_full_speed: self.is_full_speed, ..io }
    }

    /// Picked on plain sockets, it still asks for `asked`'s sizes.
    pub fn still_asking(self, asked: &Io) -> Io {
        if !self.is_fallback {
            return self;
        }
        Io { socket: asked.socket, receive_buffer: asked.receive_buffer, send_buffer: asked.send_buffer, ..self }
    }

    /// Keeps its sizes; `kept` replaces what else a fallback set.
    pub fn by_choice(self, kept: &Io) -> Io {
        if !self.is_fallback {
            return self;
        }
        Io { socket: self.socket, receive_buffer: self.receive_buffer, send_buffer: self.send_buffer, ..*kept }
    }

    /// Whether a call that moved less than asked pauses.
    pub fn pauses_short(&self) -> bool {
        self.pause_on != PauseOn::Empty
    }

    /// Whether a call that found nothing pauses.
    pub fn pauses_empty(&self) -> bool {
        self.pause_on != PauseOn::Short
    }
}

pub trait Pacing: Send + Sync {
    /// The pacing asked for; a listener may refuse its buffers.
    fn io(&self) -> Io {
        UNPACED_IO
    }
    /// The pacing in force on a listener that took `buffers`.
    fn io_over(&self, buffers: (u32, u32)) -> Io {
        // Sizes that await a new listener are not refused yet.
        if self.is_relistening() { self.io() } else { self.io().over(buffers) }
    }
    /// Changes the pacing until the app closes; false when unsupported.
    fn set_io(&self, _io: Io) -> bool {
        false
    }
    /// Receive and send buffer sizes the last connection really got.
    fn socket_buffers(&self) -> Option<(u32, u32)> {
        None
    }
    /// Whether a new socket size awaits a server restart.
    fn is_relistening(&self) -> bool {
        false
    }
    /// The room all uploads share; unbounded unless sized.
    fn upload_budget(&self) -> Arc<Budget> {
        Arc::new(Budget::unbounded())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffers_apart_override_the_shared_size() {
        let shared = Io { socket: 0x8000, receive_buffer: 0, send_buffer: 0, ..MEASURED_IO };
        assert_eq!((shared.receive_bytes(), shared.send_bytes()), (0x8000, 0x8000));
        let apart = Io { send_buffer: 0xC000, ..shared };
        assert_eq!((apart.receive_bytes(), apart.send_bytes()), (0x8000, 0xC000));
        assert!(apart.relistens(&shared) && !Io { read_max: 1, ..apart }.relistens(&apart));
        assert!(Io { socket: 0xC000, send_buffer: 0xC000, ..shared }.relistens(&apart));
        assert!(!Io { socket: 0x8000, receive_buffer: 0x8000, ..shared }.relistens(&shared));
    }

    #[test]
    fn sizes_by_choice_leave_a_fallback_behind() {
        let kept = Io { read_max: 0x4000, read_pause_ms: 8, ..MEASURED_IO };
        let fallback = Io { socket: 0x4000, receive_buffer: 0, read_pause_ms: 0, is_fallback: true, ..MEASURED_IO };
        assert_eq!(fallback.by_choice(&kept), Io { socket: 0x4000, receive_buffer: 0, ..kept });
        let tried = Io { is_fallback: false, ..fallback };
        assert_eq!(tried.by_choice(&kept), tried);
    }

    #[test]
    fn a_listener_without_the_buffers_asked_for_is_paced_as_plain() {
        let asked = Io { read_max: 0x4000, write_pause_ms: 8, queue: 3, is_full_speed: true, ..MEASURED_IO };
        assert_eq!(asked.over(asked.buffers()), asked);
        assert_eq!(asked.over((0x2000, 0)), asked, "one of the two is sized");
        let plain = asked.over((0, 0));
        assert_eq!((plain.buffers(), plain.read_pause_ms, plain.write_pause_ms), ((0, 0), 0, 0));
        assert_eq!(plain, Io { queue: 3, is_full_speed: true, ..MEASURED_IO.plain() });
        let by_hand = Io { socket: 0, receive_buffer: 0, send_buffer: 0, ..asked };
        assert_eq!(by_hand.over((0, 0)), by_hand, "nothing was refused");
    }

    #[test]
    fn a_value_picked_on_a_refused_listener_lasts_as_long_as_that_one() {
        let slower = Io { write_max: 0x2000, ..MEASURED_IO.over((0, 0)) };
        let stored = slower.still_asking(&MEASURED_IO);
        assert_eq!(stored.buffers(), MEASURED_IO.buffers(), "the next listener asks for them");
        assert_eq!(stored.over((0, 0)), slower);
        assert_eq!(stored.over(MEASURED_IO.buffers()), MEASURED_IO, "sized buffers need their rests");
        // The queue, the poller and the clock use it anyway.
        let stored = Io { queue: 3, poll_rest_us: 250, is_full_speed: true, ..stored };
        for buffers in [(0, 0), MEASURED_IO.buffers()] {
            let io = stored.over(buffers);
            assert_eq!((io.queue, io.poll_rest_us, io.is_full_speed), (3, 250, true), "{buffers:?}");
        }
        assert_eq!(slower.still_asking(&MEASURED_IO.plain()), slower, "a run given up for plain sockets stays so");
        let by_hand = Io { socket: 0x4000, ..slower }.by_choice(&MEASURED_IO);
        assert_eq!(by_hand.still_asking(&MEASURED_IO), by_hand);
    }

    #[test]
    fn pauses_follow_their_switch() {
        let on = |pause_on| {
            let io = Io { pause_on, ..MEASURED_IO };
            (io.pauses_short(), io.pauses_empty())
        };
        assert_eq!(
            [PauseOn::Both, PauseOn::Short, PauseOn::Empty].map(on),
            [(true, true), (true, false), (false, true)]
        );
        assert_eq!(UNPACED_IO.queue, MEASURED_IO.queue);
    }

    #[test]
    fn reads_as_the_debug_query() {
        let words = "read=131072 write=131072 read_pause=16 write_pause=0 socket=32768 receive=49152 send=32768 wait=poll \
            pause_on=both queue=7 rest=1000 clock=auto";
        assert_eq!(MEASURED_IO.to_string(), words);
        assert_eq!(MEASURED_IO.kept().to_string(), words[..words.find(" wait=").unwrap()]);
        assert!(UNPACED_IO.to_string().starts_with("read=4294967295 write=4294967295 read_pause=0"));
    }
}
