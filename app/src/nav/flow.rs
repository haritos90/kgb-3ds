//! What the tabs and the navigator ask of each other.

use server::state::OpenKeyboard;
use ui::Label;
use ui::model::LineField;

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
    /// Open the system keyboard, then call `Nav::typed`.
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
    /// The most UTF-16 units the line takes.
    pub most: usize,
    /// Holds writing work back until it drops.
    pub open: OpenKeyboard,
}

impl TextInput {
    /// `initial`, with room for the end the keyboard writes.
    pub fn primed(&self) -> String {
        format!("{}\0", self.initial)
    }

    /// Units the keyboard may take, `initial`'s bytes at least.
    pub fn limit(&self) -> u16 {
        // The keyboard's buffer is sliced by the text's bytes.
        u16::try_from(self.most.max(self.initial.len())).unwrap_or(u16::MAX)
    }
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
    Type(LineField),
    /// Type the search that narrows the tab's list.
    Search,
    ToggleServer,
    /// Open the list of what follows the last job.
    WhenDone,
    ApplySettings,
    /// Drop the server restart waiting for the jobs.
    DropRestart,
    /// The card's contents changed.
    FilesChanged,
    /// Open the Files tab on this file.
    ShowFile(String),
    /// Open Homebrew on this app of its table.
    ShowInHomebrew(String),
    /// Open Homebrew filtered to Updates.
    ShowHomebrewUpdates,
    /// Open Store on this game of its table.
    ShowInStore(u64),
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

#[cfg(test)]
mod tests {
    use server::config::Settings;
    use server::state::State;

    use super::TextInput;

    fn input(initial: &str, most: usize) -> TextInput {
        let open = State::new(Settings::default()).open_keyboard().unwrap();
        TextInput { hint: "", initial: initial.into(), most, open }
    }

    /// What the keyboard opens with: one unit per byte, ended.
    fn opened(text: &str) -> String {
        let (mut units, end) = (Vec::new(), text.len().checked_sub(1).expect("room for the end"));
        units.extend(text.encode_utf16().take(end).take_while(|unit| *unit != 0));
        String::from_utf16(&units).unwrap()
    }

    #[test]
    fn the_keyboard_opens_empty_or_with_the_whole_text() {
        for initial in ["", "a", "https://", "save.bin", "\u{e9}", "\u{65b0}\u{ff7}", "\u{1f600}"] {
            assert_eq!(opened(&input(initial, 255).primed()), initial);
        }
    }

    #[test]
    fn the_keyboard_takes_the_line_s_most_and_the_text_it_opens_with() {
        let limit = |initial: &str, most| input(initial, most).limit();
        assert_eq!(limit("quarry.cia", 255), 255);
        assert_eq!(limit(&"\u{65b0}".repeat(100), 255), 300, "its bytes");
        assert_eq!(limit("", usize::MAX), u16::MAX);
    }
}
