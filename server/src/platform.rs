//! What the server needs of the console, as narrow traits.

mod console;
mod fs;
mod install;
mod internet;
mod pacing;
mod radio;
mod sockets;
mod threads;
mod titles;
mod worker;

pub use console::{Console, CoreLoad, HMAC_BYTES, Handoff, Live, PARAMETER_BYTES, Power, Random, SysInfo};
pub use fs::{Entry, FileRead, FileWrite, Fs, Space};
pub use install::{Blocks, INSTALL_BLOCK, InstallMode, InstallSink, Installs, Package};
pub use internet::{Answer, Internet, Rest, STATUS_OK, STATUS_PARTIAL, STATUS_PAST_END, Said, Trust};
pub use pacing::{
    CLOCK_WORDS, Io, MAX_CALL_BYTES, MAX_PAUSE_MS, MAX_POLL_REST_US, MEASURED_IO, Pacing, PauseOn, QUEUE_BLOCKS,
    SIZED_SOCKET_BYTES, UNPACED_IO, Wait,
};
pub use radio::{Hold, Radio};
pub use sockets::{Sockets, Wire};
pub use threads::{Placement, Threads};
pub use titles::SAVE_HEADER_BYTES;
pub use titles::{
    CoreInfo, CoreMode, Covers, ExefsPart, Issuer, Items, Media, Named, OwnedItems, PlayEvent, PlayKind, Probed,
    RawTicket, Runner, SaveArchive, SaveFormat, Stage, Starts, Ticket, TicketCopy, Tie, Title, Titles,
};
pub use worker::{Role, Worker};

/// The whole console; callers ask for one narrow trait.
pub trait System: Threads + Sockets + Wire + Pacing + Console + Random + Titles + Installs + Internet {}

impl<T: Threads + Sockets + Wire + Pacing + Console + Random + Titles + Installs + Internet + ?Sized> System for T {}
