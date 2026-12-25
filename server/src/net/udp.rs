//! One non-blocking UDP socket that waits in the poller.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::os::fd::AsRawFd;

use super::waits::{Deadline, Waited, Wake, Watch};
use crate::failure::Failure;
use crate::platform::Wire;

/// Room for one reply: DNS over UDP's limit.
const REPLY_BYTES: usize = 512;
/// The dynamic port range; the console refuses port 0.
const PORTS: std::ops::RangeInclusive<u16> = 49152..=65535;
/// Ports tried before giving up.
const BIND_TRIES: u16 = 8;

/// One datagram that arrived.
#[derive(Clone, Copy, Debug)]
pub struct Datagram {
    /// Its bytes at the start of the buffer.
    pub size: usize,
    pub from: SocketAddr,
}

/// A socket on any port, waiting through the poller.
pub struct Datagrams<'a> {
    pub system: &'a dyn Wire,
    pub socket: UdpSocket,
    watch: &'a Watch<'a>,
    /// The last datagram received.
    pub buffer: [u8; REPLY_BYTES],
}

impl<'a> Datagrams<'a> {
    pub fn open(system: &'a dyn Wire, watch: &'a Watch<'a>) -> io::Result<Datagrams<'a>> {
        let socket = bind_any(system)?;
        socket.set_nonblocking(true)?;
        Ok(Datagrams { system, socket, watch, buffer: [0; REPLY_BYTES] })
    }

    /// The next datagram before `until`; none when time is up.
    pub fn next(&mut self, until: Deadline) -> io::Result<Option<Datagram>> {
        let fd = self.socket.as_raw_fd();
        // First: a peer that never pauses is never waited for.
        let mut waited = self.watch.check_by(until);
        loop {
            match waited {
                Waited::Ready => {}
                Waited::TimedOut => return Ok(None),
                Waited::Cancelled => return Err(Failure::Cancelled.io(io::ErrorKind::Interrupted)),
            }
            match self.socket.recv_from(&mut self.buffer) {
                Ok((size, from)) => return Ok(Some(Datagram { size, from })),
                Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                Err(error) => return Err(error),
            }
            waited = self.watch.wait(until, |slice| self.system.readable(fd, slice, Wake::Prompt))?;
        }
    }
}

/// A socket on a random dynamic port, or the next.
fn bind_any(system: &dyn Wire) -> io::Result<UdpSocket> {
    let mut seed = [0u8; 2];
    system.random(&mut seed);
    let span = PORTS.end() - PORTS.start() + 1;
    let first = u16::from_be_bytes(seed) % span;
    let mut failed = io::Error::from(io::ErrorKind::AddrInUse);
    for step in 0..BIND_TRIES {
        let port = PORTS.start() + (first + step) % span;
        match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, port)) {
            Ok(socket) => return Ok(socket),
            Err(error) => failed = error,
        }
    }
    Err(failed)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::net::SocketAddrV4;

    use super::*;

    /// A local server answering each datagram with `respond`.
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    pub fn stand_in(respond: impl Fn(&[u8]) -> Option<Vec<u8>> + Send + 'static) -> SocketAddrV4 {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let SocketAddr::V4(address) = socket.local_addr().unwrap() else { panic!() };
        std::thread::spawn(move || {
            let mut buffer = [0u8; REPLY_BYTES];
            while let Ok((size, from)) = socket.recv_from(&mut buffer) {
                if let Some(answer) = respond(&buffer[..size]) {
                    socket.send_to(&answer, from).unwrap();
                }
            }
        });
        address
    }
}
