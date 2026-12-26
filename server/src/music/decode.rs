//! What every decoder offers; one of each, kept.

use std::io;

use super::flac::Flac;
use super::mp3::Mp3;
use super::ogg::Ogg;
use super::tags::Tags;
use super::wav::Wav;
use super::{Codec, Format, Frame, damaged, read_some_at};
use crate::platform::FileRead;

/// Buffered SD-card read chunk size for streaming decoders.
pub(super) const CURSOR_BUF_BYTES: usize = 64 * 1024;
/// Most bytes read for one block of sound.
pub(super) const BLOCK_BYTES_MAX: u64 = 2 * 1024 * 1024;
/// Bytes read to find a place in a song.
pub(super) const SEEK_BYTES_MAX: u64 = 4 * 1024 * 1024;
/// Sample rates supported by FLAC and OGG/Vorbis decoders.
pub(super) const RATES: std::ops::RangeInclusive<u32> = 8_000..=96_000;

/// Buffered, zero-unsafe `Read + Seek` cursor over a `FileRead` handle.
pub(super) struct FileCursor {
    file: Box<dyn FileRead>,
    size: u64,
    pos: u64,
    buf: Vec<u8>,
    buf_start: u64,
    buf_len: usize,
    /// Bytes left to read before it counts as damaged.
    allowance: u64,
}

impl FileCursor {
    pub(super) fn with_buffer(file: Box<dyn FileRead>, mut buf: Vec<u8>) -> FileCursor {
        if buf.len() != CURSOR_BUF_BYTES {
            buf.resize(CURSOR_BUF_BYTES, 0);
        }
        let size = file.size();
        FileCursor { file, size, pos: 0, buf, buf_start: 0, buf_len: 0, allowance: u64::MAX }
    }

    pub(super) fn into_buffer(self) -> Vec<u8> {
        self.buf
    }

    pub(super) fn size(&self) -> u64 {
        self.size
    }

    pub(super) fn position(&self) -> u64 {
        self.pos
    }

    /// Allows `bytes` more to be read.
    pub(super) fn allow(&mut self, bytes: u64) {
        self.allowance = bytes;
    }

    /// Bytes it may still read.
    pub(super) fn allowed(&self) -> u64 {
        self.allowance
    }

    pub(super) fn seek_to(&mut self, at: u64) {
        self.pos = at.min(self.size);
    }

    #[optimize(speed)]
    fn fill(&mut self) -> io::Result<&[u8]> {
        if self.pos >= self.size {
            return Ok(&[]);
        }
        let end = self.buf_start.saturating_add(self.buf_len as u64);
        if self.pos < self.buf_start || self.pos >= end {
            if self.allowance == 0 {
                return Err(damaged());
            }
            let read = read_some_at(self.file.as_mut(), self.pos, &mut self.buf)?;
            self.allowance = self.allowance.saturating_sub(read as u64);
            self.buf_start = self.pos;
            self.buf_len = read;
            return Ok(&self.buf[..read]);
        }
        let offset = (self.pos - self.buf_start) as usize;
        Ok(&self.buf[offset..self.buf_len])
    }

    /// Reads until `out` is full or EOF.
    #[optimize(speed)]
    pub(super) fn read_some(&mut self, mut out: &mut [u8]) -> io::Result<usize> {
        let mut total = 0;
        while !out.is_empty() {
            let chunk = self.fill()?;
            if chunk.is_empty() {
                break;
            }
            let take = out.len().min(chunk.len());
            out[..take].copy_from_slice(&chunk[..take]);
            self.pos += take as u64;
            total += take;
            out = &mut out[take..];
        }
        Ok(total)
    }
}

impl io::Read for FileCursor {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        let chunk = self.fill()?;
        let take = out.len().min(chunk.len());
        out[..take].copy_from_slice(&chunk[..take]);
        self.pos += take as u64;
        Ok(take)
    }
}

impl io::Seek for FileCursor {
    fn seek(&mut self, from: io::SeekFrom) -> io::Result<u64> {
        let next = match from {
            io::SeekFrom::Start(at) => Some(at),
            io::SeekFrom::End(delta) => self.size.checked_add_signed(delta),
            io::SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
        };
        let Some(at) = next else {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        };
        self.pos = at;
        Ok(at)
    }
}

impl claxon::input::ReadBytes for FileCursor {
    #[optimize(speed)]
    fn read_u8(&mut self) -> io::Result<u8> {
        let chunk = self.fill()?;
        let Some(&byte) = chunk.first() else {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        };
        self.pos += 1;
        Ok(byte)
    }

    fn read_u8_or_eof(&mut self) -> io::Result<Option<u8>> {
        let chunk = self.fill()?;
        let Some(&byte) = chunk.first() else {
            return Ok(None);
        };
        self.pos += 1;
        Ok(Some(byte))
    }

    #[optimize(speed)]
    fn read_into(&mut self, out: &mut [u8]) -> io::Result<()> {
        if self.read_some(out)? != out.len() {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        Ok(())
    }

    fn skip(&mut self, amount: u32) -> io::Result<()> {
        let next = self.pos.checked_add(u64::from(amount));
        let Some(next) = next.filter(|next| *next <= self.size) else {
            self.pos = self.size;
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        };
        self.pos = next;
        Ok(())
    }
}

/// Parses a Vorbis comment block into `Tags`.
#[cfg(test)]
pub(super) fn vorbis_comments(body: &[u8]) -> Tags {
    super::vorbis::parse_slice(body)
}

/// A song's sound as stereo frames; buffers are made once.
pub trait Decoder: Send {
    /// Reads the head of `file`; its format.
    fn open(&mut self, file: Box<dyn FileRead>) -> io::Result<Format>;
    /// Fills `out` from where it stands; zero at the end.
    fn read(&mut self, out: &mut [Frame]) -> io::Result<usize>;
    /// Moves near `frame`, to where it says; refused, it stays.
    fn seek(&mut self, frame: u64) -> io::Result<u64> {
        let mut left = SEEK_BYTES_MAX;
        self.seek_within(frame, &mut left)
    }
    /// As `seek`; what it reads comes off `left` bytes.
    fn seek_within(&mut self, frame: u64, left: &mut u64) -> io::Result<u64>;
    /// Lets the file go.
    fn close(&mut self);
}

/// A song's format and tags, read without decoding.
pub fn probe(codec: Codec, file: &mut dyn FileRead) -> io::Result<(Format, Tags)> {
    match codec {
        Codec::Mp3 => super::mp3::probe(file),
        Codec::Wav => super::wav::probe(file),
        Codec::Flac => super::flac::probe(file),
        Codec::Ogg => super::ogg::probe(file),
    }
}

/// One decoder of each codec, made when the player starts.
pub struct Decoders {
    mp3: Mp3,
    wav: Wav,
    flac: Flac,
    ogg: Ogg,
}

impl Decoders {
    pub fn new() -> Decoders {
        Decoders { mp3: Mp3::new(), wav: Wav::new(), flac: Flac::new(), ogg: Ogg::new() }
    }

    pub fn of(&mut self, codec: Codec) -> &mut dyn Decoder {
        match codec {
            Codec::Mp3 => &mut self.mp3,
            Codec::Wav => &mut self.wav,
            Codec::Flac => &mut self.flac,
            Codec::Ogg => &mut self.ogg,
        }
    }

    /// Closes every codec's open file handle.
    pub fn close_all(&mut self) {
        self.mp3.close();
        self.wav.close();
        self.flac.close();
        self.ogg.close();
    }
}

impl Default for Decoders {
    fn default() -> Decoders {
        Decoders::new()
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read, Seek, SeekFrom};

    use claxon::input::ReadBytes;

    use super::super::tags::TEXT_MAX_CHARS;
    use super::{CURSOR_BUF_BYTES, FileCursor, vorbis_comments};
    use crate::platform::FileRead;

    struct MemFile {
        data: Vec<u8>,
    }

    impl FileRead for MemFile {
        fn size(&self) -> u64 {
            self.data.len() as u64
        }

        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
            let start = usize::try_from(offset).unwrap_or(self.data.len()).min(self.data.len());
            let take = buf.len().min(self.data.len() - start);
            buf[..take].copy_from_slice(&self.data[start..start + take]);
            Ok(take)
        }
    }

    fn make_comment_block(vendor: &[u8], entries: &[&[u8]]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend((vendor.len() as u32).to_le_bytes());
        out.extend_from_slice(vendor);
        out.extend((entries.len() as u32).to_le_bytes());
        for entry in entries {
            out.extend((entry.len() as u32).to_le_bytes());
            out.extend_from_slice(entry);
        }
        out
    }

    #[test]
    fn file_cursor_supports_read_seek_and_read_bytes() {
        let data: Vec<u8> = (0..(CURSOR_BUF_BYTES + 200)).map(|idx| (idx & 0xFF) as u8).collect();
        let mut cursor = FileCursor::with_buffer(Box::new(MemFile { data: data.clone() }), Vec::new());
        assert_eq!(cursor.size(), data.len() as u64);

        let mut empty = [];
        assert_eq!(cursor.read(&mut empty).unwrap(), 0);

        // Read across the 64 KiB buffer boundary.
        let mut head = vec![0u8; CURSOR_BUF_BYTES + 10];
        assert_eq!(cursor.read_some(&mut head).unwrap(), head.len());
        assert_eq!(head, data[..head.len()]);

        // Seek across window, end, negative, and past EOF.
        assert_eq!(cursor.seek(SeekFrom::Start(5)).unwrap(), 5);
        assert_eq!(cursor.read_u8().unwrap(), data[5]);
        assert_eq!(cursor.seek(SeekFrom::Current(10)).unwrap(), 16);
        let mut four = [0u8; 4];
        cursor.read_into(&mut four).unwrap();
        assert_eq!(four, data[16..20]);

        assert_eq!(cursor.seek(SeekFrom::End(-3)).unwrap(), data.len() as u64 - 3);
        assert_eq!(cursor.read_u8_or_eof().unwrap(), Some(data[data.len() - 3]));
        cursor.skip(2).unwrap();
        assert_eq!(cursor.read_u8_or_eof().unwrap(), None);
        assert_eq!(cursor.read_u8().unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(cursor.skip(1).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        assert_eq!(cursor.read_into(&mut four).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);

        assert_eq!(cursor.seek(SeekFrom::Current(-100_000)).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        let past = data.len() as u64 + 50;
        assert_eq!(cursor.seek(SeekFrom::Start(past)).unwrap(), past);
        assert_eq!(cursor.read(&mut four).unwrap(), 0);
    }

    #[test]
    fn vorbis_comments_handle_bounds_overflow_multivalue_and_lossy_utf8() {
        // Huge vendor length must never overflow on 32-bit usize.
        let overflow_vendor = [0xFC, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0];
        let tags = vorbis_comments(&overflow_vendor);
        assert!(tags.title.is_empty());

        let max_vendor = [0xFF, 0xFF, 0xFF, 0xFF, 1, 0, 0, 0];
        assert!(vorbis_comments(&max_vendor).title.is_empty());

        // Huge comment length or count stops cleanly.
        let mut huge_entry = Vec::new();
        huge_entry.extend(0u32.to_le_bytes());
        huge_entry.extend(u32::MAX.to_le_bytes());
        huge_entry.extend(u32::MAX.to_le_bytes());
        assert!(vorbis_comments(&huge_entry).title.is_empty());

        // First non-empty wins; lossy UTF-8 and pictures handled.
        let mut picture = b"METADATA_BLOCK_PICTURE=".to_vec();
        picture.resize(16 * 1024, b'A');
        let long_title = format!("TITLE={}", "x".repeat(TEXT_MAX_CHARS + 40));
        let block = make_comment_block(
            b"kgb",
            &[
                b"NO_EQUALS",
                b"TITLE=   ",
                long_title.as_bytes(),
                b"TITLE=Second Title",
                b"artist=Caf\xFF\x07Band",
                b"Album=First",
                b"ALBUM=Second",
                b"TRACKNUMBER=0",
                b"tracknumber=07/12",
                b"TRACKNUMBER=9",
                b"DISCNUMBER=0",
                b"discnumber=2/2",
                b"DISCNUMBER=3",
                b"albumartist=Main Collective",
                b"ALBUM ARTIST=Ignored Second",
                &picture,
            ],
        );
        let parsed = vorbis_comments(&block);
        assert_eq!(parsed.title.len(), TEXT_MAX_CHARS);
        assert_eq!(parsed.artist, "Caf\u{FFFD}Band");
        assert_eq!(parsed.album_artist, "Main Collective");
        assert_eq!(parsed.album, "First");
        assert_eq!(parsed.track, Some(7));
        assert_eq!(parsed.disc, Some(2));

        // Spaced key works case-insensitively and populates fallback artist.
        let spaced = make_comment_block(b"kgb", &[b"album artist=Harbour Band"]);
        let spaced_tags = vorbis_comments(&spaced);
        assert_eq!((spaced_tags.album_artist.as_str(), spaced_tags.artist.as_str()), ("Harbour Band", "Harbour Band"));
    }
}
