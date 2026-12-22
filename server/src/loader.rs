//! Luma3DS's homebrew loader: messages that pick the next `.3dsx`.

use std::ffi::CStr;

use crate::failure::{Failure, Fault};
use crate::platform::{Fs, Media, Power, Title};
use crate::state::Note;
use crate::storage::Storage;

mod program;

pub use program::{Broken, Flaw, Reach, check_program};

/// The loader's port, open to any process.
pub const PORT: &CStr = c"hb:ldr";
/// The title the loader runs a `.3dsx` as by default.
pub const LAUNCHER_TITLE: u64 = 0x0004_0000_0D92_1E00;
/// Platform and New 3DS bits the loader's comparison ignores.
const IGNORED_BITS: u64 = 0xF000_0000;
/// The longest path the loader keeps, in UTF-16 units.
const PATH_UNITS_MAX: usize = 255;
/// The argument block, which the loader copies whole.
pub const ARGUMENTS_BYTES: usize = 0x400;
/// What `argv[0]` puts before a path on the SD card.
const SD_PREFIX: &str = "sdmc:";
/// The loader's commands: the file, then its arguments.
const SET_TARGET: u32 = 2;
const SET_ARGUMENTS: u32 = 3;
/// The loader's receiving buffer for each command.
const TARGET_BUFFER: u32 = 0;
const ARGUMENTS_BUFFER: u32 = 1;
/// Words after a header: none plain, two translated.
const PLAIN_WORDS: u32 = 0;
const TRANSLATED_WORDS: u32 = 2;
/// The low bits that mark a static buffer descriptor.
const STATIC_BUFFER_MARK: u32 = 0x2;

/// A request's first word: its command and its word counts.
const fn header(command: u32, plain: u32, translated: u32) -> u32 {
    command << 16 | (plain & 0x3F) << 6 | (translated & 0x3F)
}

/// Has the kernel copy `bytes` into the loader's buffer `id`.
const fn static_buffer(bytes: usize, id: u32) -> u32 {
    (bytes as u32) << 14 | (id & 0xF) << 10 | STATIC_BUFFER_MARK
}

/// A request: two words and the bytes its third names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message<'a> {
    pub header: u32,
    pub descriptor: u32,
    pub bytes: &'a [u8],
}

/// An empty path: the loader forgets the file named before.
pub const FORGET: Message<'static> = Message {
    header: header(SET_TARGET, PLAIN_WORDS, TRANSLATED_WORDS),
    descriptor: static_buffer(1, TARGET_BUFFER),
    bytes: b"\0",
};

/// The card path that `argv[0]` tells, if on the card.
pub fn card_path(argument: &str) -> Option<&str> {
    argument.strip_prefix(SD_PREFIX).filter(|path| path.starts_with('/'))
}

/// Why a file cannot launch: no program, or another failure.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unfit {
    Broken(Broken),
    Failure(Failure),
}

impl From<Failure> for Unfit {
    fn from(failure: Failure) -> Self {
        Unfit::Failure(failure)
    }
}

impl From<Broken> for Unfit {
    fn from(broken: Broken) -> Self {
        Unfit::Broken(broken)
    }
}

impl From<Unfit> for Fault {
    /// A broken file is `NotAProgram`, its code the detail.
    fn from(unfit: Unfit) -> Fault {
        match unfit {
            Unfit::Broken(broken) => Fault { failure: Failure::NotAProgram, detail: Some(broken.flaw.code().into()) },
            Unfit::Failure(failure) => failure.into(),
        }
    }
}

impl Broken {
    /// The log line for a launch of `path` refused so.
    pub fn note(&self, path: &str) -> Note {
        let code = self.flaw.code();
        match self.reach {
            Some(Reach { need, have }) => Note::homebrew_launch_cut(path, code, have, need),
            None => Note::homebrew_launch_broken(path, code),
        }
    }
}

/// A `.3dsx` on the SD card, in the loader's terms.
pub struct Target {
    /// UTF-8, ending in a zero.
    path: Vec<u8>,
    arguments: Vec<u8>,
}

impl Target {
    /// Refuses a path or a file the loader cannot take.
    pub fn new(sd: &dyn Fs, path: &str) -> Result<Target, Unfit> {
        let target = Target::of(path)?;
        check_program(sd, path)?;
        Ok(target)
    }

    /// Refuses a path the loader cannot keep.
    fn of(path: &str) -> Result<Target, Failure> {
        if Storage::of(path) != Some(Storage::Sd) || path.contains('\0') {
            return Err(Failure::InvalidPath);
        }
        if path.encode_utf16().count() > PATH_UNITS_MAX {
            return Err(Failure::PathTooLong);
        }
        Ok(Target { path: [path.as_bytes(), &[0]].concat(), arguments: arguments(path) })
    }

    /// Names the file to run once.
    pub fn file(&self) -> Message<'_> {
        let descriptor = static_buffer(self.path.len(), TARGET_BUFFER);
        Message { header: header(SET_TARGET, PLAIN_WORDS, TRANSLATED_WORDS), descriptor, bytes: &self.path }
    }

    /// Hands the file its `argv`.
    pub fn arguments(&self) -> Message<'_> {
        let descriptor = static_buffer(self.arguments.len(), ARGUMENTS_BUFFER);
        Message { header: header(SET_ARGUMENTS, PLAIN_WORDS, TRANSLATED_WORDS), descriptor, bytes: &self.arguments }
    }
}

/// A count, then arguments ending in zeros: here the path.
fn arguments(path: &str) -> Vec<u8> {
    let count = 1u32.to_le_bytes();
    let mut block = [&count, SD_PREFIX.as_bytes(), path.as_bytes()].concat();
    block.resize(ARGUMENTS_BYTES, 0);
    block
}

/// Whether the loader runs a `.3dsx` as title `id`.
pub fn is_launcher(id: u64) -> bool {
    (id ^ LAUNCHER_TITLE) & !IGNORED_BITS == 0
}

/// How the app leaves for the loader; `titles` once listed.
pub fn route(has_loader: bool, runs_as_homebrew: bool, titles: Option<&[Title]>) -> Result<Power, Failure> {
    if !has_loader {
        return Err(Failure::LoaderMissing);
    }
    // A `.3dsx` already runs as the loader's title.
    if runs_as_homebrew {
        return Ok(Power::Chainload);
    }
    let launcher = titles.ok_or(Failure::TitlesUnread)?.iter().find(|title| is_launcher(title.id));
    launcher.map(|title| Power::Launch(title.id, title.media.unwrap_or(Media::Sd))).ok_or(Failure::LauncherMissing)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(id: u64, media: Media) -> Title {
        Title { id, media: Some(media), ..Title::default() }
    }

    #[test]
    fn the_file_message_names_the_sd_path_and_its_end() {
        let target = Target::of("/3ds/Checkpoint/Checkpoint.3dsx").unwrap();
        let file = target.file();
        assert_eq!(file.header, 0x0002_0002);
        assert_eq!(file.bytes, b"/3ds/Checkpoint/Checkpoint.3dsx\0");
        assert_eq!(file.descriptor, (32 << 14) | 0x2);
        assert_eq!(file.descriptor, 0x0008_0002);
    }

    #[test]
    fn a_program_knows_its_card_path_by_its_first_argument() {
        assert_eq!(card_path("sdmc:/3ds/kgb.3dsx"), Some("/3ds/kgb.3dsx"));
        // Sent over the network, it lies on no card.
        assert_eq!(["3dslink:/kgb.3dsx", "romfs:/a", "sdmc:a", ""].map(card_path), [None; 4]);
    }

    #[test]
    fn the_argument_block_is_one_sd_path_padded_to_the_whole_block() {
        let target = Target::of("/3ds/ftpd.3dsx").unwrap();
        let block = target.arguments();
        assert_eq!(block.header, 0x0003_0002);
        assert_eq!(block.descriptor, (0x400 << 14) | (1 << 10) | 0x2);
        assert_eq!(block.descriptor, 0x0100_0402);
        let text = b"sdmc:/3ds/ftpd.3dsx\0";
        assert_eq!(block.bytes.len(), ARGUMENTS_BYTES);
        assert_eq!(&block.bytes[..4], &[1, 0, 0, 0]);
        assert_eq!(&block.bytes[4..4 + text.len()], text);
        assert!(block.bytes[4 + text.len()..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_path_counts_in_utf16_units_up_to_the_loaders_room() {
        let longest = format!("/{}", "é".repeat(PATH_UNITS_MAX - 1));
        let target = Target::of(&longest).unwrap();
        assert_eq!(target.file().bytes.len(), longest.len() + 1);
        assert!(target.file().bytes.len() <= ARGUMENTS_BYTES, "fits the loader's buffer");
        assert_eq!(target.arguments().bytes.len(), ARGUMENTS_BYTES);
        assert_eq!(Target::of(&format!("{longest}x")).err(), Some(Failure::PathTooLong));
        let wide = |count| format!("/{}", "🎮".repeat(count));
        assert!(Target::of(&wide(PATH_UNITS_MAX / 2)).is_ok());
        assert_eq!(Target::of(&wide(PATH_UNITS_MAX / 2 + 1)).err(), Some(Failure::PathTooLong));
    }

    #[test]
    fn only_a_path_on_the_sd_card_is_told() {
        for path in ["3ds/a.3dsx", "/a\0b.3dsx", "/:ctrnand/a.3dsx", "/:gamecard/a.3dsx", ""] {
            assert_eq!(Target::of(path).err(), Some(Failure::InvalidPath), "{path:?}");
        }
    }

    #[test]
    fn forgetting_names_an_empty_path() {
        assert_eq!((FORGET.header, FORGET.descriptor, FORGET.bytes), (0x0002_0002, 0x0000_4002, &b"\0"[..]));
    }

    #[test]
    fn the_launcher_title_matches_whatever_its_platform_bits() {
        assert!(is_launcher(LAUNCHER_TITLE) && is_launcher(0x0004_0000_2D92_1E00));
        assert!(!is_launcher(0x0004_0000_0D92_1F00) && !is_launcher(0x0004_000E_0D92_1E00));
    }

    #[test]
    fn the_route_names_the_jump_or_the_cause() {
        let titles = [title(0x0004_0000_0005_5D00, Media::Sd), title(LAUNCHER_TITLE, Media::Nand)];
        assert_eq!(route(true, false, Some(&titles)), Ok(Power::Launch(LAUNCHER_TITLE, Media::Nand)));
        assert_eq!(route(true, true, None), Ok(Power::Chainload));
        assert_eq!(route(true, false, Some(&titles[..1])), Err(Failure::LauncherMissing));
        assert_eq!(route(true, false, None), Err(Failure::TitlesUnread));
        assert_eq!(route(false, true, Some(&titles)), Err(Failure::LoaderMissing));
        assert_eq!(route(false, false, None), Err(Failure::LoaderMissing));
    }
}
