//! Plain HTTP over a socket, for `http` links.

use std::io::{self, Read, Write};

use server::failure::{Failure, Fault};
use server::homebrew::fetch::FetchError;

use super::socket::{Lost, Socket};

/// A socket as `std::io`; its failures read as the client's.
pub struct Plain<'a>(pub Socket<'a>);

fn lost(error: &Lost) -> io::Error {
    io::Error::other(match error {
        Lost::TimedOut => FetchError::TimedOut,
        Lost::Cancelled => FetchError::Lost(Fault::cancelled()),
        Lost::Broken => FetchError::Lost(Failure::ConnectionClosed.into()),
    })
}

impl Read for Plain<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        embedded_io::Read::read(&mut self.0, buffer).map_err(|error| lost(&error))
    }
}

impl Write for Plain<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        embedded_io::Write::write(&mut self.0, buffer).map_err(|error| lost(&error))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
