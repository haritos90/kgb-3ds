//! Listening, waiting and tuning sockets.

use std::io;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::fd::RawFd;

use crate::failure::Failure;
use crate::net::waits::{Deadline, Wake};

pub trait Sockets: Send + Sync {
    /// The address listeners bind.
    fn listen_address(&self) -> Ipv4Addr {
        Ipv4Addr::UNSPECIFIED
    }
    /// A listener whose connections get the system's buffers.
    fn listen(&self, port: u16) -> io::Result<TcpListener> {
        let bound = TcpListener::bind((self.listen_address(), port));
        bound.map_err(|error| Failure::PortUnavailable.io_from(&error))
    }
    /// A listener whose connections get these buffers; zero keeps one.
    fn listen_sized(&self, port: u16, _receive: u32, _send: u32) -> io::Result<TcpListener> {
        self.listen(port)
    }
    /// Options for an accepted connection.
    fn tune(&self, stream: &TcpStream);
    /// Waits for bytes; false once `until` passes or `wake` ends.
    fn readable(&self, fd: RawFd, until: Deadline, wake: Wake<'_>) -> io::Result<bool>;
    /// Waits until `fd` takes bytes; false once `until` passed.
    fn writable(&self, fd: RawFd, until: Deadline) -> io::Result<bool>;
}

/// A datagram socket waits and picks random ports.
pub trait Wire: Sockets + super::Random {}

impl<T: Sockets + super::Random + ?Sized> Wire for T {}
