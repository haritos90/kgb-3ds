//! A music player: decoders, a queue, a view.

pub mod cache;
pub mod cover;
pub mod decode;
pub mod firmware;
pub mod flac;
pub mod folder;
pub mod library;
pub mod link;
pub mod mp3;
pub mod ogg;
pub mod player;
pub mod playlists;
pub mod queue;
pub mod resume;
pub mod ring;
pub mod tags;
mod vorbis;
pub mod wav;

use std::io;

use crate::card::read_exact_at;
use crate::failure::Failure;
use crate::platform::FileRead;

/// One stereo sample pair, as the sound service plays it.
pub type Frame = [i16; 2];

/// How a song that plays is coded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Codec {
    Mp3,
    Wav,
    Flac,
    Ogg,
}

impl Codec {
    pub fn name(self) -> &'static str {
        match self {
            Codec::Mp3 => "MP3",
            Codec::Wav => "WAV",
            Codec::Flac => "FLAC",
            Codec::Ogg => "OGG",
        }
    }
}

/// What a file's name says about its sound.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Plays(Codec),
    /// A sound format that does not play; its name.
    Unsupported(&'static str),
    NotSound,
}

/// Sound formats listed although they do not play.
const UNSUPPORTED: [(&str, &str); 6] =
    [("opus", "OPUS"), ("m4a", "AAC"), ("aac", "AAC"), ("wma", "WMA"), ("aif", "AIFF"), ("aiff", "AIFF")];

impl Kind {
    pub fn of(name: &str) -> Kind {
        let extension = name.rsplit_once('.').map_or(String::new(), |(_, after)| after.to_ascii_lowercase());
        match extension.as_str() {
            "mp3" => Kind::Plays(Codec::Mp3),
            "wav" => Kind::Plays(Codec::Wav),
            "flac" => Kind::Plays(Codec::Flac),
            "ogg" | "oga" => Kind::Plays(Codec::Ogg),
            other => UNSUPPORTED
                .iter()
                .find(|(known, _)| *known == other)
                .map_or(Kind::NotSound, |(_, format)| Kind::Unsupported(format)),
        }
    }
}

/// What the head of a song says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Format {
    pub codec: Codec,
    /// Frames a second.
    pub rate: u32,
    pub channels: u8,
    /// Kilobits a second; the mean for a variable rate.
    pub kbps: u32,
    /// Frames in the song, when the head tells.
    pub frames: Option<u64>,
}

impl Format {
    /// The song's length in milliseconds, when known.
    pub fn millis(&self) -> Option<u64> {
        self.frames.map(|frames| frames_to_millis(frames, self.rate))
    }
}

pub fn frames_to_millis(frames: u64, rate: u32) -> u64 {
    frames.saturating_mul(1000) / u64::from(rate.max(1))
}

pub fn millis_to_frames(millis: u64, rate: u32) -> u64 {
    millis.saturating_mul(u64::from(rate)) / 1000
}

/// A song that cannot be read as its kind says.
pub fn damaged() -> io::Error {
    Failure::SongDamaged.io(io::ErrorKind::InvalidData)
}

/// A song coded in a way that does not play.
pub fn unsupported() -> io::Error {
    Failure::SongUnsupported.io(io::ErrorKind::Unsupported)
}

/// Whether the song is at fault, not the card.
pub(crate) fn is_song_at_fault(cause: &io::Error) -> bool {
    matches!(Failure::carried(cause), Some(Failure::SongDamaged | Failure::SongUnsupported))
}

/// Reads from `at` until full or at the end.
pub fn read_some_at(file: &mut dyn FileRead, at: u64, buffer: &mut [u8]) -> io::Result<usize> {
    let wanted = usize::try_from(file.size().saturating_sub(at)).unwrap_or(usize::MAX).min(buffer.len());
    read_exact_at(file, at, &mut buffer[..wanted])?;
    Ok(wanted)
}

#[cfg(test)]
pub(crate) mod tests;
