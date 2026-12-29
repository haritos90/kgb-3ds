//! Persistent last-played track, position, and queue source across restarts.

#[cfg(test)]
mod tests;

use std::io;
use std::str::Split;

use crate::card::{self, dirs};
use crate::failure::Failure;
use crate::music::playlists::is_early;
use crate::platform::Fs;
use crate::storage::MUSIC_RESUME_FILE;

/// Largest resume file read from or written to SD.
pub const FILE_BYTES_MAX: usize = 8 * 1024;
const MAGIC: &str = "music-resume";
const FORMAT: u32 = 1;
const END: &str = "end";
const RECORD: &str = "r";
const FIELD: char = '\t';
const SOURCE_FOLDER: &str = "folder";
const SOURCE_PLAYLIST: &str = "playlist";
const SOURCE_ARTIST: &str = "artist";
const SOURCE_ALBUM: &str = "album";
const SOURCE_ARTIST_ALBUM: &str = "artist_album";
const SOURCE_SINGLE: &str = "single";
const PATH_BYTES_MAX: usize = 1024;
const TEXT_BYTES_MAX: usize = 512;
const ID_BYTES_MAX: usize = 64;

/// Where the resumed playback queue came from.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub enum ResumeSource {
    /// A music folder whose songs were queued.
    Folder(String),
    /// A saved playlist or Favorites, by ID.
    Playlist(String),
    /// An artist group across the music library.
    Artist(String),
    /// An album group across the music library.
    Album(String),
    /// One album under a specific artist in the library.
    ArtistAlbum { artist: String, album: String },
    /// Fallback rebuilding sibling tracks from the track's folder.
    #[default]
    Single,
}

/// Last active song and playback position persisted across restarts.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Resume {
    pub track_path: String,
    pub title: String,
    pub artist: String,
    pub elapsed_ms: u64,
    pub length_ms: Option<u64>,
    pub source: ResumeSource,
}

/// One TSV line being written.
struct Line(String);

impl Line {
    fn new(tag: &str) -> Line {
        Line(tag.to_string())
    }

    fn escaped(mut self, text: &str) -> Line {
        self.0.push(FIELD);
        for character in text.chars() {
            match character {
                '\\' => self.0.push_str("\\\\"),
                '\t' => self.0.push_str("\\t"),
                '\n' => self.0.push_str("\\n"),
                '\r' => self.0.push_str("\\r"),
                other => self.0.push(other),
            }
        }
        self
    }

    fn plain(mut self, text: &str) -> Line {
        self.0.push(FIELD);
        self.0.push_str(text);
        self
    }
}

/// Fields of one TSV line; any fault marks it bad.
struct Fields<'a> {
    split: Split<'a, char>,
    is_bad: bool,
}

impl<'a> Fields<'a> {
    fn new(line: &'a str) -> Fields<'a> {
        Fields { split: line.split(FIELD), is_bad: false }
    }

    fn raw(&mut self) -> &'a str {
        let field = self.split.next();
        self.is_bad |= field.is_none();
        field.unwrap_or_default()
    }

    fn words(&mut self) -> String {
        let raw = self.raw();
        unescape(raw, &mut self.is_bad)
    }

    fn is_done(&mut self) -> bool {
        !self.is_bad && self.split.next().is_none()
    }
}

fn unescape(raw: &str, is_bad: &mut bool) -> String {
    let mut text = String::new();
    let mut characters = raw.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            text.push(character);
            continue;
        }
        match characters.next() {
            Some('t') => text.push('\t'),
            Some('n') => text.push('\n'),
            Some('r') => text.push('\r'),
            Some(other) => text.push(other),
            None => *is_bad = true,
        }
    }
    text
}

fn truncate_utf8(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn is_valid_path(path: &str) -> bool {
    path.starts_with('/') && path.len() <= PATH_BYTES_MAX && !path.contains('\0')
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= ID_BYTES_MAX
        && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn is_valid_tag(text: &str) -> bool {
    text.len() <= TEXT_BYTES_MAX && !text.contains('\0')
}

/// Encodes `resume` with a trailing CRC32 checksum.
#[optimize(size)]
pub fn encode(resume: &Resume) -> Option<String> {
    if !is_valid_path(&resume.track_path) {
        return None;
    }
    let title = truncate_utf8(&resume.title, TEXT_BYTES_MAX);
    let artist = truncate_utf8(&resume.artist, TEXT_BYTES_MAX);
    let elapsed = resume.elapsed_ms.to_string();
    let length = resume.length_ms.map_or_else(String::new, |value| value.to_string());
    let base =
        Line::new(RECORD).escaped(&resume.track_path).escaped(title).escaped(artist).plain(&elapsed).plain(&length);
    // An unsaved list has no lasting ID to keep.
    let source = match &resume.source {
        ResumeSource::Playlist(id) if is_early(id) => &ResumeSource::Single,
        source => source,
    };
    let record = match source {
        ResumeSource::Folder(folder) if is_valid_path(folder) => base.plain(SOURCE_FOLDER).escaped(folder),
        ResumeSource::Playlist(id) if is_valid_id(id) => base.plain(SOURCE_PLAYLIST).escaped(id),
        ResumeSource::Artist(name) if !name.contains('\0') => {
            base.plain(SOURCE_ARTIST).escaped(truncate_utf8(name, TEXT_BYTES_MAX))
        }
        ResumeSource::Album(name) if !name.contains('\0') => {
            base.plain(SOURCE_ALBUM).escaped(truncate_utf8(name, TEXT_BYTES_MAX))
        }
        ResumeSource::ArtistAlbum { artist, album } if !artist.contains('\0') && !album.contains('\0') => base
            .plain(SOURCE_ARTIST_ALBUM)
            .escaped(truncate_utf8(artist, TEXT_BYTES_MAX))
            .escaped(truncate_utf8(album, TEXT_BYTES_MAX)),
        ResumeSource::Single => base.plain(SOURCE_SINGLE).escaped(""),
        ResumeSource::Folder(_)
        | ResumeSource::Playlist(_)
        | ResumeSource::Artist(_)
        | ResumeSource::Album(_)
        | ResumeSource::ArtistAlbum { .. } => return None,
    }
    .0;
    let body = format!("{MAGIC}{FIELD}{FORMAT}\n{record}\n");
    let sum = crc32fast::hash(body.as_bytes());
    let text = format!("{body}{END}{FIELD}1{FIELD}{sum:08x}\n");
    (text.len() <= FILE_BYTES_MAX).then_some(text)
}

/// Decodes a saved resume snapshot; none when damaged or unknown.
#[optimize(size)]
pub fn decode(bytes: &[u8]) -> Option<Resume> {
    if bytes.len() > FILE_BYTES_MAX {
        return None;
    }
    let text = std::str::from_utf8(bytes).ok()?;
    if text.contains('\r') {
        return None;
    }
    let (body, last) = text.split_at(text.strip_suffix('\n')?.rfind('\n')? + 1);
    let mut tail = last.trim_end_matches('\n').split(FIELD);
    (tail.next()? == END).then_some(())?;
    let count: usize = tail.next()?.parse().ok()?;
    let sum = u32::from_str_radix(tail.next()?, 16).ok()?;
    (count == 1 && tail.next().is_none() && crc32fast::hash(body.as_bytes()) == sum).then_some(())?;

    let mut lines = body.lines();
    let mut head = lines.next()?.split(FIELD);
    let is_known = head.next()? == MAGIC && head.next()?.parse::<u32>().ok()? == FORMAT && head.next().is_none();
    let record = lines.next()?;
    (is_known && lines.next().is_none()).then_some(())?;

    let mut fields = Fields::new(record);
    (fields.raw() == RECORD).then_some(())?;
    let track_path = fields.words();
    let title = fields.words();
    let artist = fields.words();
    let elapsed_ms: u64 = fields.raw().parse().ok()?;
    let length_raw = fields.raw();
    let length_ms = if length_raw.is_empty() { None } else { Some(length_raw.parse().ok()?) };
    let source_kind = fields.raw();
    let source = match source_kind {
        SOURCE_FOLDER => {
            let folder = fields.words();
            (fields.is_done() && is_valid_path(&folder)).then_some(ResumeSource::Folder(folder))?
        }
        SOURCE_PLAYLIST => {
            let id = fields.words();
            (fields.is_done() && is_valid_id(&id)).then_some(ResumeSource::Playlist(id))?
        }
        SOURCE_ARTIST => {
            let name = fields.words();
            (fields.is_done() && is_valid_tag(&name)).then_some(ResumeSource::Artist(name))?
        }
        SOURCE_ALBUM => {
            let name = fields.words();
            (fields.is_done() && is_valid_tag(&name)).then_some(ResumeSource::Album(name))?
        }
        SOURCE_ARTIST_ALBUM => {
            let artist = fields.words();
            let album = fields.words();
            (fields.is_done() && is_valid_tag(&artist) && is_valid_tag(&album))
                .then_some(ResumeSource::ArtistAlbum { artist, album })?
        }
        SOURCE_SINGLE => {
            let arg = fields.words();
            (fields.is_done() && arg.is_empty()).then_some(ResumeSource::Single)?
        }
        _ => return None,
    };
    if !is_valid_path(&track_path) {
        return None;
    }
    Some(Resume { track_path, title, artist, elapsed_ms, length_ms, source })
}

/// Reads saved playback resume; none when missing or bad.
pub fn load(fs: &dyn Fs) -> Option<Resume> {
    let bytes = card::read_kept(fs, MUSIC_RESUME_FILE, FILE_BYTES_MAX as u64).ok()?;
    decode(&bytes)
}

/// Atomically persists `resume` to the app folder.
pub fn save(fs: &dyn Fs, resume: &Resume) -> io::Result<()> {
    let text = encode(resume).ok_or_else(|| Failure::InvalidPath.io(io::ErrorKind::InvalidInput))?;
    card::ensure_dirs(fs, dirs::APP)?;
    card::write_whole(fs, MUSIC_RESUME_FILE, text.as_bytes())
}

/// Deletes the saved resume file if present.
pub fn clear(fs: &dyn Fs) -> io::Result<()> {
    match card::remove_kept(fs, MUSIC_RESUME_FILE) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}
