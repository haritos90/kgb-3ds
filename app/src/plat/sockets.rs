//! Listening sockets, their buffer sizes and the server's pacing.

use std::ffi::c_int;
use std::io;
use std::mem::ManuallyDrop;
use std::net::{TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use ctru::services::soc::Soc;
use ctru_sys::SOCU_ShutdownSockets;
use server::failure::Failure;
use server::lock::LockExt;
use server::platform::Io;

/// An `int` socket option's size.
const OPTION_BYTES: libc::socklen_t = size_of::<c_int>() as libc::socklen_t;
/// Connections the listener keeps waiting.
const LISTEN_BACKLOG: c_int = 4;

/// Sockets, for as long as it lives.
pub struct Service(());

impl Service {
    pub fn open(buffer_bytes: usize) -> ctru::Result<Service> {
        // Its own drop removes the device that live threads use.
        let _kept = ManuallyDrop::new(Soc::init_with_buffer_size(buffer_bytes)?);
        Ok(Service(()))
    }
}

impl Drop for Service {
    /// Closes every socket; threads still using one get errors.
    fn drop(&mut self) {
        // SAFETY: a plain request to the service; takes nothing.
        unsafe { SOCU_ShutdownSockets() };
    }
}

/// A step of opening a listener.
#[derive(Clone, Copy, Debug)]
enum Step {
    Socket,
    Reuse,
    ReceiveBuffer,
    SendBuffer,
    Bind,
    Listen,
}

/// The error of `step`, with the system's code.
fn failed(step: Step) -> io::Error {
    let os = io::Error::last_os_error();
    let code = os.raw_os_error().unwrap_or_default();
    Failure::PortUnavailable.io_with(os.kind(), format!("{step:?} {code}"))
}

/// A listener on `port`; buffers are sized before it listens.
pub(super) fn listen(port: u16, receive: u32, send: u32) -> io::Result<TcpListener> {
    // SAFETY: takes plain numbers.
    let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) };
    if fd < 0 {
        return Err(failed(Step::Socket));
    }
    // SAFETY: `fd` is a fresh socket nothing else owns.
    let listener = unsafe { TcpListener::from_raw_fd(fd) };
    // SAFETY: an open socket and a live `int` of `OPTION_BYTES`.
    let set = |name: c_int, value: c_int| unsafe {
        libc::setsockopt(fd, libc::SOL_SOCKET, name, (&raw const value).cast(), OPTION_BYTES)
    };
    if set(libc::SO_REUSEADDR, 1) != 0 {
        return Err(failed(Step::Reuse));
    }
    let sizes = [(libc::SO_RCVBUF, receive, Step::ReceiveBuffer), (libc::SO_SNDBUF, send, Step::SendBuffer)];
    for (name, size, step) in sizes.into_iter().filter(|(_, size, _)| *size > 0) {
        if set(name, size as c_int) != 0 {
            return Err(failed(step));
        }
    }
    let address = libc::sockaddr_in {
        sin_family: libc::AF_INET as libc::sa_family_t,
        sin_port: port.to_be(),
        sin_addr: libc::in_addr { s_addr: 0 },
        sin_zero: [0; 8],
    };
    let length = size_of::<libc::sockaddr_in>() as libc::socklen_t;
    // SAFETY: an open socket and a live `length`-byte address.
    if unsafe { libc::bind(fd, (&raw const address).cast(), length) } != 0 {
        return Err(failed(Step::Bind));
    }
    // SAFETY: an open, bound socket.
    if unsafe { libc::listen(fd, LISTEN_BACKLOG) } != 0 {
        return Err(failed(Step::Listen));
    }
    Ok(listener)
}

/// The pacing in force, shared by the server's threads.
pub(super) struct Pacing(Mutex<Io>);

impl Pacing {
    pub(super) fn new(io: &Io) -> Pacing {
        Pacing(Mutex::new(*io))
    }

    pub(super) fn load(&self) -> Io {
        *self.0.locked()
    }

    /// Takes `io`; true when connections need a new listener.
    pub(super) fn store(&self, io: &Io) -> bool {
        std::mem::replace(&mut *self.0.locked(), *io).relistens(io)
    }
}

/// The buffer sizes the first connection of a listener got.
#[derive(Default)]
pub(super) struct Buffers {
    pub(super) receive_bytes: AtomicU32,
    pub(super) send_bytes: AtomicU32,
    /// Connections share their listener's sizes: read once.
    is_noted: AtomicBool,
}

impl Buffers {
    pub(super) fn note(&self, stream: &TcpStream) {
        if self.is_noted.swap(true, Ordering::Relaxed) {
            return;
        }
        let fd = stream.as_raw_fd();
        for (slot, option) in [(&self.receive_bytes, libc::SO_RCVBUF), (&self.send_bytes, libc::SO_SNDBUF)] {
            let (mut got, mut length): (c_int, libc::socklen_t) = (0, OPTION_BYTES);
            // SAFETY: an open socket; `got` and `length` are live locals.
            if unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, option, (&raw mut got).cast(), &raw mut length) } == 0 {
                slot.store(got.max(0) as u32, Ordering::Relaxed);
            }
        }
    }

    /// A new listener's first connection is read again.
    pub(super) fn forget(&self) {
        self.is_noted.store(false, Ordering::Relaxed);
    }
}
