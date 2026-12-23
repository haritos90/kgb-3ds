//! Why the server is not running, or how it started.

use server::failure::Fault;
use ui::Label;

use crate::language;

/// The server's state in a few words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Note {
    #[default]
    Stopped,
    Serving,
    /// Serving on another port than the preferred one.
    PortBusy(u16),
    StartFailed(Fault),
    Exit,
    WaitingForWifi,
    Restarting,
    SettingsChanged,
    WokeFromSleep,
    SocketSizeChanged,
    /// Session tokens need the system's random numbers.
    NoRandom,
}

impl Note {
    /// In lower case, as the log writes it.
    pub fn text(&self) -> String {
        let plain = language::string;
        match self {
            Note::Stopped => plain(Label::NoteStopped),
            Note::Serving => plain(Label::NoteServing),
            Note::PortBusy(port) => language::fill(Label::NotePortBusy, &[&port.to_string()]),
            Note::StartFailed(fault) => language::fill(Label::NoteStartFailed, &[&fault.cause(language::current())]),
            Note::Exit => plain(Label::NoteExit),
            Note::WaitingForWifi => plain(Label::NoteWaitingForWifi),
            Note::Restarting => plain(Label::NoteRestarting),
            Note::SettingsChanged => plain(Label::NoteSettingsChanged),
            Note::WokeFromSleep => plain(Label::NoteWokeFromSleep),
            Note::SocketSizeChanged => plain(Label::NoteSocketSizeChanged),
            Note::NoRandom => plain(Label::NoteNoRandom),
        }
    }
}
