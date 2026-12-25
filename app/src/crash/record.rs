//! A panic as the card keeps it, of fixed length.

use std::fmt::{self, Write};
use std::panic::PanicHookInfo;

use server::VERSION;

/// Small enough for the stack of any thread that panics.
pub const BYTES: usize = 256;
const FILL: u8 = b' ';
const END: u8 = b'\n';
/// Parts the fields: mark, version, thread, place, message.
const GAP: char = '\t';
const GAPS: usize = 4;
/// Marks a record the log has yet to tell.
const NEW: &str = "new";
const TOLD: &str = "old";
const _: () = assert!(NEW.len() == TOLD.len());
/// Bytes a source path takes at most, its end kept.
const PATH_BYTES: usize = 100;
/// Follows a package's own folder in a path.
const SOURCES: &[u8] = b"/src/";
/// Stands for the part of a message left out.
const CUT: &str = "…";

/// Writes fields one after another, up to the end.
struct Line<'a> {
    bytes: &'a mut [u8],
    length: usize,
}

impl Line<'_> {
    /// Adds what of `text` leaves `spare` bytes; whether all.
    fn push(&mut self, text: &str, spare: usize) -> bool {
        let fits = text.floor_char_boundary(self.bytes.len().saturating_sub(self.length + spare));
        let free = self.bytes.iter_mut().skip(self.length);
        free.zip(text.bytes().take(fits)).for_each(|(to, byte)| *to = byte);
        self.length += fits;
        fits == text.len()
    }
}

impl Write for Line<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push(text, 0);
        Ok(())
    }
}

/// `file` from its package on, without the build's folders.
fn source(file: &str) -> &str {
    let bytes = file.as_bytes();
    let is_outside = bytes.starts_with(b"/");
    let package_ends = bytes.windows(SOURCES.len()).rposition(|part| part == SOURCES).unwrap_or(bytes.len());
    let package = bytes.iter().take(package_ends).rposition(|byte| *byte == b'/');
    let from = package.filter(|_| is_outside).map_or(0, |at| at + 1);
    let from = from.max(file.len().saturating_sub(PATH_BYTES));
    file.get(file.ceil_char_boundary(from)..).unwrap_or_default()
}

/// What std quotes that is code, not data.
const QUOTED_CODE: [&str; 8] = [
    "`Option::unwrap()`",
    "`Result::unwrap()`",
    "`Result::unwrap_err()`",
    "`None`",
    "`Ok`",
    "`Err`",
    "`left == right`",
    "`left != right`",
];

/// `said` up to its first path, quote or list.
fn plain(said: &str) -> &str {
    let (mut code_ends, mut word_starts, mut before) = (0, 0, ' ');
    for (at, letter) in said.char_indices() {
        if at < code_ends {
            continue;
        }
        let cut = match letter {
            '`' => {
                let rest = said.get(at..).unwrap_or_default();
                let code = QUOTED_CODE.iter().find(|code| rest.starts_with(**code));
                code_ends = code.map_or(0, |code| at + code.len());
                code.is_none().then_some(at)
            }
            // A path may hold spaces: its end is unknown.
            '/' | '\\' => Some(word_starts),
            '"' | '[' => Some(at),
            '\'' if !before.is_ascii_alphanumeric() => Some(at),
            _ if letter.is_control() => Some(at),
            _ => None,
        };
        if let Some(cut) = cut {
            return said.get(..cut).unwrap_or_default();
        }
        if letter == ' ' {
            word_starts = at + 1;
        }
        before = letter;
    }
    said
}

/// A panic's line, and whether the log told it.
#[derive(Clone)]
pub struct Record([u8; BYTES]);

/// What a record tells.
pub struct Panic<'a> {
    pub is_told: bool,
    pub version: &'a str,
    pub thread: &'a str,
    /// The source file, line and column.
    pub place: &'a str,
    pub said: Option<&'a str>,
}

impl Record {
    /// Made in the panic hook; no heap, lock or panic.
    pub fn of(info: &PanicHookInfo<'_>, thread: &str) -> Record {
        let mut record = Record([FILL; BYTES]);
        let [bytes @ .., last] = &mut record.0;
        *last = END;
        let mut line = Line { bytes, length: 0 };
        write!(line, "{NEW}{GAP}{VERSION}{GAP}{thread}{GAP}").ok();
        if let Some(place) = info.location() {
            write!(line, "{}:{}:{}", source(place.file()), place.line(), place.column()).ok();
        }
        write!(line, "{GAP}").ok();
        let said = info.payload_as_str().unwrap_or_default();
        let kept = plain(said);
        let is_written = line.push(kept, CUT.len());
        if !is_written || kept.len() < said.len() {
            line.push(CUT, 0);
        }
        record
    }

    /// The record in `bytes`; none when damaged or cut off.
    pub fn read(bytes: &[u8]) -> Option<Record> {
        let record = Record(bytes.try_into().ok()?);
        record.panic().is_some().then_some(record)
    }

    pub fn bytes(&self) -> &[u8; BYTES] {
        &self.0
    }

    /// Its fields; none when they do not hold together.
    pub fn panic(&self) -> Option<Panic<'_>> {
        let text = str::from_utf8(self.0.strip_suffix(&[END])?).ok()?;
        if text.matches(char::is_control).count() != GAPS || text.matches(GAP).count() != GAPS {
            return None;
        }
        let mut fields = text.trim_end_matches(char::from(FILL)).split(GAP);
        let is_told = match fields.next()? {
            NEW => false,
            TOLD => true,
            _ => return None,
        };
        let (version, thread, place) = (fields.next()?, fields.next()?, fields.next()?);
        let said = fields.next().filter(|said| !said.is_empty());
        Some(Panic { is_told, version, thread, place, said })
    }

    pub fn mark_told(&mut self) {
        self.0[..TOLD.len()].copy_from_slice(TOLD.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_ends_before_its_first_path_quote_or_list() {
        let whole = [
            "index out of bounds: the len is 3 but the index is 7",
            "called `Option::unwrap()` on a `None` value",
            "assertion `left == right` failed: it doesn't fit",
            "start byte index 9 is out of bounds for string of length 4",
        ];
        for said in whole {
            assert_eq!(plain(said), said);
        }
        let rows = [
            ("no /roms/My Game.gba there", "no "),
            ("cannot open sdmc:/3ds/kgb/saves/My Game", "cannot open "),
            ("GET https://example.com/a?token=b", "GET "),
            ("My\\Game is gone", ""),
            (
                "called `Result::unwrap()` on an `Err` value: \"My Game\"",
                "called `Result::unwrap()` on an `Err` value: ",
            ),
            ("cannot cut `My Game` at 3", "cannot cut "),
            (
                "byte index 1 is not a char boundary; it is inside 'é' (bytes 0..2)",
                "byte index 1 is not a char boundary; it is inside ",
            ),
            ("FromUtf8Error { bytes: [77, 121] }", "FromUtf8Error { bytes: "),
            ("assertion `left == right` failed\n  left: 1", "assertion `left == right` failed"),
        ];
        for (said, kept) in rows {
            assert_eq!(plain(said), kept);
        }
    }

    #[test]
    fn a_place_names_no_folder_of_the_build() {
        let rows = [
            ("app/src/run.rs", "app/src/run.rs"),
            ("vendor/tls/src/lib.rs", "vendor/tls/src/lib.rs"),
            ("/rustc/0a1b2c/library/core/src/str/mod.rs", "core/src/str/mod.rs"),
            ("/build/someone/registry/src/index-19/png-0.18.0/src/decoder/zlib.rs", "png-0.18.0/src/decoder/zlib.rs"),
            ("/build/someone/out/tables.rs", "tables.rs"),
        ];
        for (file, kept) in rows {
            assert_eq!(source(file), kept);
        }
        let deep = format!("app/src/{}mod.rs", "é/".repeat(PATH_BYTES));
        assert!(source(&deep).len() <= PATH_BYTES && source(&deep).ends_with("é/mod.rs"));
    }
}
