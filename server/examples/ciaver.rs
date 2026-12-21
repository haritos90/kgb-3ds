//! Sets a CIA's title version and its ticket's fixed ID.

use std::io;

use server::cia::{self, Header, TMD_VERSION_AT};
use server::titles::tickets::{APP_TICKET_ID, VERSION_AT, set_id};

fn main() -> io::Result<()> {
    let mut arguments = std::env::args().skip(1);
    let (Some(path), Some(version)) = (arguments.next(), arguments.next().and_then(|value| value.parse::<u16>().ok()))
    else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "usage: ciaver <file.cia> <version>"));
    };
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "not a CIA");
    let mut cia = std::fs::read(&path)?;
    let header = Header::parse(&cia).ok_or_else(bad)?;
    // Each version field sits past its section's signature.
    let field = |section: u64, at: usize| {
        let start = usize::try_from(section).ok()?;
        Some(start + cia::sig_size(cia.get(start..)?)? + at)
    };
    let fields = [field(header.tmd_offset(), TMD_VERSION_AT), field(header.ticket_offset(), VERSION_AT)];
    for at in fields {
        let at = at.ok_or_else(bad)?;
        cia.get_mut(at..at + size_of::<u16>()).ok_or_else(bad)?.copy_from_slice(&version.to_be_bytes());
    }
    let ticket = usize::try_from(header.ticket_offset()).map_err(|_| bad())?;
    set_id(cia.get_mut(ticket..).ok_or_else(bad)?, APP_TICKET_ID).ok_or_else(bad)?;
    std::fs::write(&path, cia)
}
