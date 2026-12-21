//! The client against known answers.

mod handshakes;
mod hop;
mod hostile;
mod known;
mod latch;
mod records;
pub(in crate::net) mod server;
mod vectors;

use std::io::{self, Cursor, Read, Write};

/// A stream in memory: the server's bytes, and those written.
pub struct Wire {
    pub input: Cursor<Vec<u8>>,
    pub output: Vec<u8>,
}

impl Wire {
    pub fn new(input: impl Into<Vec<u8>>) -> Wire {
        Wire { input: Cursor::new(input.into()), output: Vec::new() }
    }
}

impl Read for Wire {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.input.read(buffer)
    }
}

impl Write for Wire {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.output.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
