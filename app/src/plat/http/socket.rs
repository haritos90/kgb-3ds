//! A non-blocking TCP socket for the TLS client.

use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd};

use embedded_io::{ErrorType, Read, Write};
use server::failure::Fault;
use server::homebrew::fetch::FetchError;
use server::homebrew::response::Target;
use server::net::dns::{self, Names};
use server::net::waits::{CONNECT_TIMEOUT, Deadline, Lost, Wake, Watch};
use server::platform::Sockets;

/// An IPv4 socket address's size.
const ADDRESS_BYTES: libc::socklen_t = size_of::<libc::sockaddr_in>() as libc::socklen_t;

/// Whether a connect call says the socket is connected.
fn is_connected(stream: &TcpStream, to: &libc::sockaddr_in) -> io::Result<bool> {
    // SAFETY: an open socket and a live address that long.
    if unsafe { libc::connect(stream.as_raw_fd(), (&raw const *to).cast(), ADDRESS_BYTES) } == 0 {
        return Ok(true);
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::EISCONN) => Ok(true),
        Some(libc::EINPROGRESS | libc::EALREADY | libc::EAGAIN) => Ok(false),
        _ => Err(error),
    }
}

/// A socket connected to `address`, or why not.
fn connected(sockets: &dyn Sockets, address: Ipv4Addr, port: u16, watch: &Watch<'_>) -> Result<TcpStream, FetchError> {
    let broken = |error: io::Error| FetchError::Lost(Fault::of_io(&error));
    let until = Deadline::after(CONNECT_TIMEOUT);
    // SAFETY: takes plain numbers.
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) };
    if fd < 0 {
        return Err(broken(io::Error::last_os_error()));
    }
    // SAFETY: `fd` is a fresh socket nothing else owns.
    let stream = unsafe { TcpStream::from_raw_fd(fd) };
    stream.set_nonblocking(true).map_err(broken)?;
    let to = libc::sockaddr_in {
        sin_family: libc::AF_INET as libc::sa_family_t,
        sin_port: port.to_be(),
        sin_addr: libc::in_addr { s_addr: u32::from(address).to_be() },
        sin_zero: [0; 8],
    };
    // The connect goes on in the background.
    let mut is_done = is_connected(&stream, &to).map_err(broken)?;
    while !is_done {
        let waited = watch.wait(until, |slice| sockets.writable(fd, slice)).map_err(broken)?;
        if let Some(ended) = FetchError::gave_up(waited) {
            return Err(ended);
        }
        // Connecting again tells how it went.
        is_done = is_connected(&stream, &to).map_err(broken)?;
    }
    Ok(stream)
}

/// A connected socket, closed when dropped.
pub struct Socket<'a> {
    stream: TcpStream,
    /// The address it reached.
    peer: Ipv4Addr,
    sockets: &'a dyn Sockets,
    watch: &'a Watch<'a>,
}

impl<'a> Socket<'a> {
    /// Connects to the first of the host's addresses that answers.
    pub fn connect(
        sockets: &'a dyn Sockets,
        names: &mut Names<'_>,
        target: &Target,
        watch: &'a Watch<'a>,
    ) -> Result<Socket<'a>, FetchError> {
        let addresses = names.addresses(&target.host, watch).map_err(FetchError::Unresolved)?;
        let mut failed = FetchError::Unresolved(dns::Failure::NotFound);
        for address in addresses {
            match connected(sockets, *address, target.port, watch) {
                Ok(stream) => return Ok(Socket { stream, peer: *address, sockets, watch }),
                // A refused address lets the next one try.
                Err(FetchError::Lost(fault)) if !fault.is_cancelled() => failed = FetchError::Lost(fault),
                Err(error) => return Err(error),
            }
        }
        Err(failed)
    }

    /// Connects to `peer` alone: no look-up, no other address.
    pub fn dial(
        sockets: &'a dyn Sockets,
        peer: Ipv4Addr,
        port: u16,
        watch: &'a Watch<'a>,
    ) -> Result<Socket<'a>, FetchError> {
        connected(sockets, peer, port, watch).map(|stream| Socket { stream, peer, sockets, watch })
    }

    pub fn peer(&self) -> Ipv4Addr {
        self.peer
    }
}

impl ErrorType for Socket<'_> {
    type Error = Lost;
}

impl Read for Socket<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Lost> {
        let fd = self.stream.as_raw_fd();
        self.watch.until_moved(|| self.stream.read(buffer), |slice| self.sockets.readable(fd, slice, Wake::Prompt))
    }
}

impl Write for Socket<'_> {
    fn write(&mut self, buffer: &[u8]) -> Result<usize, Lost> {
        let fd = self.stream.as_raw_fd();
        self.watch.until_moved(|| self.stream.write(buffer), |slice| self.sockets.writable(fd, slice))
    }

    fn flush(&mut self) -> Result<(), Lost> {
        Ok(())
    }
}
