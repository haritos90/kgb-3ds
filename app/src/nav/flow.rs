//! What the tabs and the navigator ask of each other.

use ui::Label;

use super::code::Code;
use super::confirm::Ask;
use super::titles::LaunchPrep;

pub enum Flow {
    Stay,
    /// Nothing changed: nothing to draw.
    Still,
    Exit,
    /// Turn the screens off.
    Dark,
    /// Ask for a line of text, then call `Nav::typed`.
    Type(TextInput),
    /// Save both screens as they are shown.
    Screenshot,
    /// Show a note over both screens for a moment.
    Note(Label),
}

/// What the system keyboard shows when it opens.
pub struct TextInput {
    pub hint: &'static str,
    pub initial: String,
}

/// What a tab's input asks of the navigator.
pub(super) enum Effect {
    None,
    /// Open a prompt.
    Ask(Ask),
    /// Prepare a launch prompt off the screen thread.
    PrepareLaunch(LaunchPrep),
    /// Show a link as a QR code.
    Qr(Code),
    /// Ask for a line of text.
    Type(TextInput),
    ToggleServer,
    ApplySettings,
    /// Drop the server restart waiting for the Activities.
    DropRestart,
    /// The card's contents changed.
    FilesChanged,
    /// Open the Files tab on this file.
    ShowFile(String),
    /// Open the Store on this app of its table.
    ShowInStore(String),
    /// Queue playable siblings from Files and open Music Now Playing.
    PlayAudio {
        folder: String,
        files: Vec<(String, u64, u64)>,
        first: usize,
    },
    Screenshot,
    /// Turn both screens off.
    ScreensOff,
    /// Open the release notes.
    Notes,
    /// Nothing changed: nothing to draw.
    Still,
    /// Leave the app, as START does.
    Exit,
}
