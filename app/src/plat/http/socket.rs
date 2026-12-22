//! A non-blocking TCP socket for the TLS client.

use std::fmt;
use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd};

use embedded_io::{ErrorKind, ErrorType, Read, Write};
use server::failure::Fault;
use server::homebrew::fetch::FetchError;
use server::homebrew::response::Target;
use server::net::dns::{self, Names};
use server::net::waits::{self, CONNECT_TIMEOUT, Deadline, FETCH_TIMEOUT, Waited, Wake, Watch};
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
fn connected(
    sockets: &dyn Sockets,
    address: Ipv4Addr,
    port: u16,
    watch: Option<&Watch<'_>>,
) -> Result<TcpStream, FetchError> {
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
        let waited = waits::watched(watch, until, |slice| sockets.writable(fd, slice)).map_err(broken)?;
        if let Some(ended) = FetchError::gave_up(waited) {
            return Err(ended);
        }
        // Connecting again tells how it went.
        is_done = is_connected(&stream, &to).map_err(broken)?;
    }
    Ok(stream)
}

/// Which way bytes move.
#[derive(Clone, Copy)]
enum Way {
    In,
    Out,
}

/// A connected socket, closed when dropped.
pub struct Socket<'a> {
    stream: TcpStream,
    /// The address it reached.
    peer: Ipv4Addr,
    sockets: &'a dyn Sockets,
    /// What a link's waits heed; none for other fetches.
    watch: Option<&'a Watch<'a>>,
}

impl<'a> Socket<'a> {
    /// Connects to the first of the host's addresses that answers.
    pub fn connect(
        sockets: &'a dyn Sockets,
        names: &mut Names<'_>,
        target: &Target,
        watch: Option<&'a Watch<'a>>,
    ) -> Result<Socket<'a>, FetchError> {
        let addresses = names.addresses(&target.host).map_err(FetchError::Unresolved)?;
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
        watch: Option<&'a Watch<'a>>,
    ) -> Result<Socket<'a>, FetchError> {
        connected(sockets, peer, port, watch).map(|stream| Socket { stream, peer, sockets, watch })
    }

    pub fn peer(&self) -> Ipv4Addr {
        self.peer
    }

    /// Repeats `call` until bytes move or the site stays silent.
    fn until_moved(&self, way: Way, mut call: impl FnMut(&TcpStream) -> io::Result<usize>) -> Result<usize, Lost> {
        let until = Deadline::after(FETCH_TIMEOUT);
        loop {
            match call(&self.stream) {
                Ok(moved) => {
                    self.watch.iter().for_each(|watch| watch.moved(moved));
                    return Ok(moved);
                }
                Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => {}
                Err(_) => return Err(Lost::Broken),
            }
            let fd = self.stream.as_raw_fd();
            let waited = waits::watched(self.watch, until, |slice| match way {
                Way::In => self.sockets.readable(fd, slice, Wake::Prompt),
                Way::Out => self.sockets.writable(fd, slice),
            });
            match waited {
                Ok(Waited::Ready) => {}
                Ok(Waited::TimedOut) => return Err(Lost::TimedOut),
                Ok(Waited::Cancelled) => return Err(Lost::Cancelled),
                Err(_) => return Err(Lost::Broken),
            }
        }
    }
}

/// Why a read or write moved nothing.
#[derive(Debug)]
pub enum Lost {
    /// The site stayed silent too long.
    TimedOut,
    /// The link's transfer was cancelled.
    Cancelled,
    Broken,
}

/// Its name; the client turns it into a `FetchError`.
impl fmt::Display for Lost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

impl std::error::Error for Lost {}

impl embedded_io::Error for Lost {
    fn kind(&self) -> ErrorKind {
        match self {
            Lost::TimedOut => ErrorKind::TimedOut,
            Lost::Cancelled => ErrorKind::Interrupted,
            Lost::Broken => ErrorKind::Other,
        }
    }
}

impl ErrorType for Socket<'_> {
    type Error = Lost;
}

impl Read for Socket<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> Result<usize, Lost> {
        self.until_moved(Way::In, |mut stream| stream.read(buffer))
    }
}

impl Write for Socket<'_> {
    fn write(&mut self, buffer: &[u8]) -> Result<usize, Lost> {
        self.until_moved(Way::Out, |mut stream| stream.write(buffer))
    }

    fn flush(&mut self) -> Result<(), Lost> {
        Ok(())
    }
}
