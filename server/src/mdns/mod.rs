//! Bonjour: claims a `.local` name and answers for the console.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::lock::LockExt;
use crate::net::dns::reverse_question;
use crate::net::dns::wire::{ASK_RECURSION, Header};
use crate::net::stopping::Exited;
use crate::net::waits::{Deadline, STOP_TIMEOUT, Wake};
use crate::period::{ANNOUNCE_AT, MDNS_LEAST_WAIT, NAME_QUESTION_GAP, PROBE_GAP, REPLY_WINDOW};
use crate::platform::{Sockets, System, Worker};
use crate::state::Note;
use crate::state::State;

mod heard;
mod records;

use heard::{DeviceName, Heard};
pub use records::{Records, Service};

/// The host name asked for first.
pub const NAME: &str = crate::ID;
pub const GROUP: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353);
/// Probes sent before the name counts as free.
const PROBES: u32 = 3;
/// Questions sent for one device's name.
const NAME_TRIES: u8 = 3;
const PACKET_BYTES: usize = 1500;
/// Packets read before the timers run again.
const PACKETS_PER_WAKE: usize = 16;
/// Replies a second, to the group and to hosts each.
const MOST_REPLIES: u8 = 10;
/// Link-local packets travel with this hop limit.
const MULTICAST_TTL: u32 = 255;

fn name(n: u32) -> String {
    if n == 1 { NAME.into() } else { format!("{NAME}-{n}") }
}

/// Answers mDNS queries for the console until stopped.
pub struct Responder {
    stop: Arc<AtomicBool>,
    exited: Arc<Exited>,
    /// The port it listens on; 0 picks a free one.
    port: u16,
}

impl Responder {
    /// Claims a free name and publishes it in `host`.
    pub fn start(
        system: &Arc<dyn System>,
        state: Arc<State>,
        service: Service,
        port: u16,
        group: SocketAddrV4,
        host: Arc<Mutex<Option<String>>>,
        dns: Vec<SocketAddrV4>,
    ) -> io::Result<Responder> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port))?;
        let port = socket.local_addr()?.port();
        socket.set_nonblocking(true)?;
        if group.ip().is_multicast() {
            socket.join_multicast_v4(group.ip(), &Ipv4Addr::UNSPECIFIED)?;
            let _ = socket.set_multicast_ttl_v4(MULTICAST_TTL);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let exited = Arc::new(Exited::default());
        let (worker_stop, worker_exited) = (stop.clone(), exited.clone());
        let poll = system.clone();
        system.spawn(
            Worker::Mdns,
            Box::new(move || {
                let mut publisher = Publisher::new(&state, &socket, service, group, &host);
                publisher.dns = dns;
                serve(poll.as_ref(), &worker_stop, &mut publisher);
                *host.locked() = None;
                worker_exited.set();
            }),
        )?;
        Ok(Responder { stop, exited, port })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Tells the thread to end, without waiting.
    pub fn halt(&self) {
        self.stop.store(true, Ordering::Release);
    }

    pub fn has_stopped(&self) -> bool {
        self.exited.is_set()
    }

    pub fn stop(&self) {
        self.halt();
        self.exited.wait(STOP_TIMEOUT);
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The blocks that private networks take their addresses from.
const PRIVATE_BLOCKS: [(Ipv4Addr, u32); 5] = [
    (Ipv4Addr::new(192, 168, 0, 0), 16),
    (Ipv4Addr::new(10, 0, 0, 0), 8),
    (Ipv4Addr::new(172, 16, 0, 0), 12),
    (Ipv4Addr::new(169, 254, 0, 0), 16),
    (Ipv4Addr::new(100, 64, 0, 0), 10),
];
/// The network assumed around any other address.
const OTHER_NETWORK_BITS: u32 = 24;

/// Whether `other` may be on the network of `own`.
fn is_near(own: Ipv4Addr, other: Ipv4Addr) -> bool {
    // No mask is known here: a private block counts whole.
    let is_in = |ip: Ipv4Addr, (block, bits): (Ipv4Addr, u32)| (u32::from(ip) ^ u32::from(block)) >> (32 - bits) == 0;
    let block = PRIVATE_BLOCKS.into_iter().find(|block| is_in(own, *block));
    is_in(other, block.unwrap_or((own, OTHER_NETWORK_BITS)))
}

/// The running second's replies: to hosts, to the group.
struct Budget {
    since: Instant,
    sent: [u8; 2],
}

impl Budget {
    /// Whether one more may go out at `now`.
    fn takes(&mut self, is_to_group: bool, now: Instant) -> bool {
        if now.saturating_duration_since(self.since) >= REPLY_WINDOW {
            *self = Budget { since: now, sent: [0; 2] };
        }
        let sent = &mut self.sent[usize::from(is_to_group)];
        let has_room = *sent < MOST_REPLIES;
        *sent += u8::from(has_room);
        has_room
    }
}

/// Where the responder stands with its name.
#[derive(Clone, Copy)]
enum Phase {
    /// Asking whether the name is free.
    Probing { sent: u32, next: Instant },
    /// Answering, with this many announcements sent.
    Live { since: Instant, announced: usize },
}

impl Phase {
    /// When the timers must next be looked at.
    fn next_wake(self, now: Instant) -> Instant {
        match self {
            // New devices are asked their names within a gap.
            Phase::Live { since, announced } => {
                let gap = now + NAME_QUESTION_GAP;
                ANNOUNCE_AT.get(announced).map_or(gap, |at| (since + *at).min(gap))
            }
            Phase::Probing { next, .. } => next,
        }
    }
}

/// One name being claimed, then answered for.
struct Publisher<'a> {
    state: &'a State,
    socket: &'a UdpSocket,
    service: Service,
    group: SocketAddrV4,
    host: &'a Mutex<Option<String>>,
    /// Counts the names tried: the id, then `-2`, and on.
    number: u32,
    records: Records,
    phase: Phase,
    budget: Budget,
    /// Asked once for names Bonjour misses.
    dns: Vec<SocketAddrV4>,
}

impl<'a> Publisher<'a> {
    fn new(
        state: &'a State,
        socket: &'a UdpSocket,
        service: Service,
        group: SocketAddrV4,
        host: &'a Mutex<Option<String>>,
    ) -> Self {
        let phase = Phase::Probing { sent: 0, next: Instant::now() };
        Publisher {
            state,
            socket,
            service,
            group,
            host,
            number: 1,
            records: Records::new(&name(1), service),
            phase,
            budget: Budget { since: Instant::now(), sent: [0; 2] },
            dns: Vec::new(),
        }
    }

    /// A lost packet is asked for or sent again.
    fn send(&self, packet: &[u8], to: SocketAddrV4) {
        let _ = self.socket.send_to(packet, to);
    }

    /// Sends the probe or the announcement that is due.
    #[inline(never)]
    #[optimize(size)]
    fn advance(&mut self, now: Instant) {
        let due = |since: Instant, announced: usize| ANNOUNCE_AT.get(announced).is_some_and(|at| now >= since + *at);
        self.phase = match self.phase {
            Phase::Probing { sent, next } if now >= next && sent < PROBES => {
                self.send(&self.records.probe(), self.group);
                Phase::Probing { sent: sent + 1, next: now + PROBE_GAP }
            }
            Phase::Probing { next, .. } if now >= next => {
                *self.host.locked() = Some(self.records.host().to_string());
                Phase::Live { since: now, announced: 0 }
            }
            Phase::Live { since, announced } if due(since, announced) => {
                self.send(&self.records.announcement(None), self.group);
                Phase::Live { since, announced: announced + 1 }
            }
            waiting => waiting,
        };
        if matches!(self.phase, Phase::Live { .. }) {
            self.ask_names(now);
        }
    }

    /// Asks the group, then DNS once, for missing names.
    #[inline(never)]
    #[optimize(size)]
    fn ask_names(&self, now: Instant) {
        for ip in self.state.names_due(now, NAME_QUESTION_GAP, NAME_TRIES) {
            self.send(&reverse_question(0, 0, ip), self.group);
        }
        for ip in self.state.dns_names_due(now, NAME_TRIES) {
            let question = reverse_question(0, ASK_RECURSION, ip);
            self.dns.iter().for_each(|server| self.send(&question, *server));
            if self.state.wants_verbose() {
                self.state.log(Note::device_name_asked(&ip.to_string(), self.dns.len() as u64));
            }
        }
    }

    /// Until when the socket may be waited on.
    fn deadline(&self, now: Instant) -> Deadline {
        Deadline::at(self.phase.next_wake(now).max(now + MDNS_LEAST_WAIT))
    }

    /// Reads what arrived: a conflict renames, a query is answered.
    #[inline(never)]
    #[optimize(size)]
    fn hear(&mut self, buffer: &mut [u8]) {
        for _ in 0..PACKETS_PER_WAKE {
            let Ok((length, from)) = self.socket.recv_from(buffer) else { break };
            let SocketAddr::V4(from) = from else { continue };
            let message = &buffer[..length];
            let Some(header) = Header::read(message) else { continue };
            if header.is_response() {
                let Heard { is_conflict, names } = heard::read(message, &header, &self.records);
                if is_conflict {
                    self.rename();
                    break;
                }
                for DeviceName { ip, name } in names {
                    let shown = name.clone();
                    if self.state.name_device(ip, name) {
                        self.state.log(Note::device_named(&ip.to_string(), &shown));
                    }
                }
            } else if matches!(self.phase, Phase::Live { .. }) {
                let is_legacy = from.port() != self.group.port();
                if let Some(reply) = self.records.answer(message, &header, is_legacy)
                    && let Some(to) = self.receiver(reply.is_unicast, from, is_legacy)
                    && self.budget.takes(to == self.group, Instant::now())
                {
                    self.send(&reply.packet, to);
                }
            }
        }
    }

    /// Who gets a reply to `from`; no far host directly.
    fn receiver(&self, is_unicast: bool, from: SocketAddrV4, is_legacy: bool) -> Option<SocketAddrV4> {
        if is_unicast && is_near(self.service.ip, *from.ip()) {
            return Some(from);
        }
        // A legacy asker does not hear the group.
        (!is_legacy).then_some(self.group)
    }

    /// Starts over under the next name.
    #[inline(never)]
    #[optimize(size)]
    fn rename(&mut self) {
        self.number += 1;
        let renamed = Records::new(&name(self.number), self.service);
        self.state.log(Note::bonjour_taken(self.records.host(), renamed.host()));
        self.records = renamed;
        self.phase = Phase::Probing { sent: 0, next: Instant::now() };
        *self.host.locked() = None;
    }

    /// Tells the network the records are gone.
    fn leave(&self) {
        if matches!(self.phase, Phase::Live { .. }) {
            self.send(&self.records.announcement(Some(0)), self.group);
        }
    }
}

#[inline(never)]
#[optimize(size)]
fn serve(system: &dyn Sockets, stop: &Arc<AtomicBool>, publisher: &mut Publisher) {
    let mut buffer = [0u8; PACKET_BYTES];
    let mut is_failing = false;
    while !stop.load(Ordering::Acquire) {
        let now = Instant::now();
        publisher.advance(now);
        match system.readable(publisher.socket.as_raw_fd(), publisher.deadline(now), Wake::Idle(stop)) {
            Ok(is_ready) => {
                is_failing = false;
                if is_ready {
                    publisher.hear(&mut buffer);
                }
            }
            Err(error) => {
                // A run of failures is logged once.
                if !is_failing {
                    publisher.state.log(Note::bonjour_unavailable(&error));
                }
                is_failing = true;
                std::thread::sleep(PROBE_GAP);
            }
        }
    }
    publisher.leave();
}

#[cfg(test)]
mod tests;
