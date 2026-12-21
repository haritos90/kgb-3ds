//! Text files read for the screen: capped and lossy.

use std::io;

use crate::card::read_exact_at;
use crate::platform::Fs;

pub mod edit;

/// The most bytes read from the start of a text.
pub const TEXT_CAP_BYTES: u64 = 256 << 10;
/// A tab takes the room of this many spaces.
const TAB_SPACES: &str = "    ";

/// The start of a text file, ready to wrap.
#[derive(Debug, PartialEq, Eq)]
pub struct Text {
    /// Lines joined by `\n`; tabs as spaces, other controls dropped.
    pub body: String,
    /// The file goes on past what was read.
    pub is_cut: bool,
}

/// The first `most` bytes of `path`; bad bytes become `�`.
pub fn read(fs: &dyn Fs, path: &str, most: u64) -> io::Result<Text> {
    let mut file = fs.open(path)?;
    let size = file.size();
    let length = usize::try_from(size.min(most)).map_err(|_| io::Error::from(io::ErrorKind::FileTooLarge))?;
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
    bytes.resize(length, 0);
    read_exact_at(file.as_mut(), 0, &mut bytes)?;
    let is_cut = size > most;
    if is_cut {
        // A character cut in two at the end is dropped.
        let whole = std::str::from_utf8(&bytes)
            .err()
            .filter(|error| error.error_len().is_none())
            .map(|error| error.valid_up_to());
        bytes.truncate(whole.unwrap_or(length));
    }
    Ok(Text { body: clean(&String::from_utf8_lossy(&bytes)), is_cut })
}

/// Line ends as `\n`, tabs as spaces, no other controls.
fn clean(text: &str) -> String {
    let mut body = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' | '\n' => body.push('\n'),
            '\t' => body.push_str(TAB_SPACES),
            character if character.is_control() => {}
            character => body.push(character),
        }
    }
    body
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::host::HostFs;

    fn card(name: &str, bytes: &[u8]) -> HostFs {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/text-unit").join(name);
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("log.txt"), bytes).unwrap();
        HostFs::new(&root).unwrap()
    }

    #[test]
    fn lines_come_clean_and_bad_bytes_show() {
        let fs = card("clean", b"one\r\ntwo\rthree\n\tfour\x07\xFF end");
        let text = read(&fs, "/log.txt", TEXT_CAP_BYTES).unwrap();
        assert_eq!(text, Text { body: "one\ntwo\nthree\n    four\u{FFFD} end".into(), is_cut: false });
        assert!(read(&fs, "/none.txt", TEXT_CAP_BYTES).is_err());
    }

    #[test]
    fn a_long_file_is_cut_between_characters() {
        let fs = card("cut", "abé€xyz".as_bytes());
        // "é" takes two bytes, "€" three; the cap splits "€".
        assert_eq!(read(&fs, "/log.txt", 5).unwrap(), Text { body: "abé".into(), is_cut: true });
        assert_eq!(read(&fs, "/log.txt", 4).unwrap(), Text { body: "abé".into(), is_cut: true });
        assert_eq!(read(&fs, "/log.txt", 3).unwrap(), Text { body: "ab".into(), is_cut: true });
        assert!(!read(&fs, "/log.txt", 64).unwrap().is_cut);
    }
}
