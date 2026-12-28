//! Each page's controls, declared once: the key and its label.

use super::Key;
use crate::lang::Label;

/// A control: the key that acts, its button's label.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Binding {
    pub key: Key,
    pub label: Label,
}

impl Binding {
    pub const fn new(key: Key, label: Label) -> Binding {
        Binding { key, label }
    }
}

/// Opens or acts on the row under the cursor.
pub const CHOOSE: Key = Key::A;
/// Step to the tab on either side.
pub const TABS: [Key; 2] = [Key::L, Key::R];

/// Leaves the app from every tab; Home shows it.
pub const EXIT: Binding = Binding::new(Key::Start, Label::ControlExit);

/// The keys that, held together, save a screenshot.
pub mod screenshot {
    use super::Key;

    /// On every console.
    pub const X_Y: [Key; 2] = [Key::X, Key::Y];
    /// A New 3DS's shoulder keys.
    pub const ZL_ZR: [Key; 2] = [Key::ZL, Key::ZR];
}

/// The first tab: the server's row, then the selected job's.
pub mod home {
    use super::{Binding, EXIT, Key, Label};

    /// Stops the server, or starts it.
    pub const SERVER: Key = Key::B;
    pub const STOP: Binding = Binding::new(SERVER, Label::ControlStop);
    pub const START: Binding = Binding::new(SERVER, Label::ControlStart);
    /// Installs what a link points to.
    pub const REMOTE: Binding = Binding::new(Key::Y, Label::ControlRemoteInstall);
    pub const QR: Binding = Binding::new(Key::X, Label::ControlQrCode);
    pub const SCREENS_OFF: Binding = Binding::new(Key::Select, Label::ControlScreenOff);
    /// The row after the server's own button.
    pub const ROW: [Binding; 4] = [REMOTE, QR, SCREENS_OFF, EXIT];
    /// What may be done with the selected job.
    pub const OPTIONS: Binding = Binding::new(Key::A, Label::ControlOptions);
}

/// The pad as buttons: rows, lines and pages.
pub mod arrows {
    use super::{Binding, Key, Label};

    pub const UP: Binding = Binding::new(Key::Up, Label::ControlUp);
    pub const DOWN: Binding = Binding::new(Key::Down, Label::ControlDown);
    pub const LINE_UP: Binding = Binding::new(Key::Up, Label::ControlLineUp);
    pub const LINE_DOWN: Binding = Binding::new(Key::Down, Label::ControlLineDown);
    pub const PAGE_UP: Binding = Binding::new(Key::Left, Label::ControlPageUp);
    pub const PAGE_DOWN: Binding = Binding::new(Key::Right, Label::ControlPageDown);
    /// Lines and pages of a long text.
    pub const PAGER: [Binding; 4] = [LINE_UP, LINE_DOWN, PAGE_UP, PAGE_DOWN];
}

/// The log page: lines, pages, save; the reader above.
pub mod log {
    use super::arrows::{LINE_DOWN, LINE_UP};
    use super::{Binding, Key, Label};

    pub const OLDER: Binding = Binding::new(Key::Left, Label::ControlOlder);
    pub const NEWER: Binding = Binding::new(Key::Right, Label::ControlNewer);
    pub const SAVE: Binding = Binding::new(Key::X, Label::ControlSave);
    pub const READER: Binding = Binding::new(Key::Y, Label::ControlReader);
    pub const ROW: [Binding; 5] = [LINE_UP, LINE_DOWN, OLDER, NEWER, SAVE];
}

/// Under a picture.
pub mod picture {
    use super::{Binding, Key, Label};

    pub const PREVIOUS: Binding = Binding::new(Key::Left, Label::ControlPrevious);
    pub const NEXT: Binding = Binding::new(Key::Right, Label::ControlNext);
    pub const ZOOM: Binding = Binding::new(Key::A, Label::ControlZoom);
    pub const FILL: Binding = Binding::new(Key::Y, Label::ControlFill);
    /// A picture of both screens: each on its own screen.
    pub const SCREENS: Binding = Binding::new(FILL.key, Label::ControlScreens);
    pub const OPTIONS: Binding = Binding::new(Key::X, Label::ControlOptions);
    pub const BACK: Binding = Binding::new(Key::B, Label::ControlBack);
}

/// The browsing panel's slots, also while a folder is chosen.
pub mod files {
    use super::{Binding, Key, Label};

    /// What A does to the item; its label names it.
    pub const PRIMARY: Key = Key::A;
    /// A's label while the item has no action.
    pub const OPEN: Binding = Binding::new(PRIMARY, Label::ControlOpen);
    pub const OPTIONS: Binding = Binding::new(Key::X, Label::ControlOptions);
    pub const VIEW: Binding = Binding::new(Key::Y, Label::ControlView);
    pub const SELECT: Binding = Binding::new(Key::Select, Label::ControlSelect);
    pub const USE_FOLDER: Binding = Binding::new(VIEW.key, Label::ControlUseFolder);
    pub const NEW_FOLDER: Binding = Binding::new(OPTIONS.key, Label::ControlNewFolder);
    pub const CANCEL: Binding = Binding::new(SELECT.key, Label::ControlCancel);
}

/// The playing song: songs, seeking, and the queue's order.
pub mod music {
    use super::{Binding, Key, Label};

    pub const PREVIOUS: Binding = Binding::new(Key::Up, Label::ControlPrevious);
    pub const NEXT: Binding = Binding::new(Key::Down, Label::ControlNext);
    pub const BACK_10: Binding = Binding::new(Key::Left, Label::ControlBack10);
    pub const AHEAD_10: Binding = Binding::new(Key::Right, Label::ControlAhead10);
    pub const SHUFFLE: Binding = Binding::new(Key::Y, Label::ControlShuffle);
    pub const OPTIONS: Binding = Binding::new(Key::X, Label::ControlOptions);
    pub const REPEAT: Binding = Binding::new(Key::Select, Label::ControlRepeat);
    pub const PAUSE: Binding = Binding::new(Key::A, Label::ControlPause);
    pub const PLAY: Binding = Binding::new(Key::A, Label::ControlPlay);
    /// On the song list: returns to the playing page.
    pub const NOW_PLAYING: Binding = Binding::new(Key::Y, Label::ControlPlaying);
    /// On the song list: opens the sort choices.
    pub const SORT: Binding = Binding::new(Key::Select, Label::ControlSort);
}

/// The selected title's actions after the arrows.
pub mod titles {
    use super::{Binding, Key, Label};

    pub const OPTIONS: Binding = Binding::new(Key::A, Label::ControlOptions);
    pub const PROPERTIES: Binding = Binding::new(Key::X, Label::ControlProperties);
    pub const VIEW: Binding = Binding::new(Key::Y, Label::ControlView);
}

/// The Store's selected row, and the section shown.
pub mod store {
    use super::{Binding, Key, Label};

    pub const OPTIONS: Binding = Binding::new(Key::A, Label::ControlOptions);
    pub const SHOTS: Binding = Binding::new(Key::X, Label::ControlShots);
    pub const DOWNLOAD: Binding = Binding::new(Key::X, Label::ControlDownload);
    pub const RETRY: Binding = Binding::new(Key::X, Label::ControlRetry);
    pub const VIEW: Binding = Binding::new(Key::Y, Label::ControlView);
    /// Steps to the next store; the key line names it.
    pub const STORE: Binding = Binding::new(Key::Select, Label::HintStore);
    /// Opens the Store platform picker.
    pub const PLATFORM: Binding = Binding::new(Key::Select, Label::HintPlatform);
}
