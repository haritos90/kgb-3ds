//! Music playback preferences kept in settings.

/// Maximum software volume level, in percent.
pub const MAX_MUSIC_VOLUME: u8 = 100;
/// Default software volume level, in percent.
pub const DEFAULT_MUSIC_VOLUME: u8 = MAX_MUSIC_VOLUME;

/// What follows the last song, or the song itself.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Repeat {
    #[default]
    Off,
    /// The queue starts again after its last song.
    Folder,
    Song,
}

impl Repeat {
    pub const ALL: [Repeat; 3] = [Repeat::Off, Repeat::Folder, Repeat::Song];

    pub fn next(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::Folder,
            Repeat::Folder => Repeat::Song,
            Repeat::Song => Repeat::Off,
        }
    }
}
