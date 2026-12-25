//! Background threads, by what they do, and their stack class.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Waits for connections or packets; needs little stack.
    Listen,
    /// Serves connections.
    Net,
    /// Second half of a transfer pipeline.
    Io,
    /// Install queue and other background work.
    Service,
    /// Decodes songs ahead of the sound hardware.
    Sound,
    /// Asks the console's services, a small call at a time.
    Standing,
}

/// A background thread, named by what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Worker {
    /// Starts and stops the server off the screen thread.
    Server,
    /// Takes new connections.
    Accept,
    /// Serves connections, one at a time.
    Connection,
    Mdns,
    /// Reads a download's file ahead.
    DownloadIo,
    /// Writes an upload's blocks.
    UploadIo,
    InstallQueue,
    /// The internet speed test's HTTPS client.
    SpeedTest,
    UpdateCheck,
    OldTickets,
    /// Writes the Done list to the card.
    Keep,
    ClockCheck,
    ClockChange,
    /// A screen's slow read.
    Lane,
    Screenshot,
    /// Reads the game card.
    Card,
    /// The socket poller.
    Poll,
    /// Reads the lid, the status and the card slot.
    Standing,
    /// Lists and dates the installed titles.
    Titles,
    /// Copies a `.3dsx` into `/3ds`.
    Place,
    Copy,
    Move,
    Delete,
    /// Adds up files and folders.
    Measure,
    Extract,
    Convert,
    /// Reads the camera's pictures for a QR code.
    Scan,
    /// Decodes the playing song.
    Music,
}

impl Worker {
    /// Its thread's name, as the log shows it.
    pub fn as_str(self) -> &'static str {
        match self {
            Worker::Server => "server",
            Worker::Accept => "accept",
            Worker::Connection => "connection",
            Worker::Mdns => "mdns",
            Worker::DownloadIo => "download-io",
            Worker::UploadIo => "upload-io",
            Worker::InstallQueue => "install-queue",
            Worker::SpeedTest => "speed-test",
            Worker::UpdateCheck => "update-check",
            Worker::OldTickets => "old-tickets",
            Worker::Keep => "keep",
            Worker::ClockCheck => "clock-check",
            Worker::ClockChange => "clock-change",
            Worker::Lane => "lane",
            Worker::Screenshot => "screenshot",
            Worker::Card => "card",
            Worker::Poll => "poll",
            Worker::Standing => "standing",
            Worker::Titles => "titles",
            Worker::Place => "place",
            Worker::Copy => "copy",
            Worker::Move => "move",
            Worker::Delete => "delete",
            Worker::Measure => "measure",
            Worker::Extract => "extract",
            Worker::Convert => "convert",
            Worker::Scan => "scan",
            Worker::Music => "music",
        }
    }

    /// The stack and priority it needs.
    pub fn role(self) -> Role {
        match self {
            Worker::Accept | Worker::Mdns | Worker::Poll => Role::Listen,
            Worker::Connection => Role::Net,
            Worker::DownloadIo | Worker::UploadIo | Worker::Screenshot | Worker::Place | Worker::Scan => Role::Io,
            Worker::Server
            | Worker::InstallQueue
            | Worker::SpeedTest
            | Worker::UpdateCheck
            | Worker::OldTickets
            | Worker::Keep
            | Worker::ClockCheck
            | Worker::ClockChange
            | Worker::Lane
            | Worker::Card
            | Worker::Titles
            | Worker::Copy
            | Worker::Move
            | Worker::Delete
            | Worker::Measure
            | Worker::Extract
            | Worker::Convert => Role::Service,
            Worker::Music => Role::Sound,
            Worker::Standing => Role::Standing,
        }
    }
}
