//! What a file is, as the file-type table says.

use server::file_type::{self, Action, Destination, FileType, Install, Kind, Name};
use server::music;
use server::paths;
use server::platform::Entry;
use server::retroarch::System;
use server::state::{Subject, Transfer};
use ui::Label;
use ui::model::FileKind;
use ui::screens::{self, NameRoom};

use crate::language;

/// Installs as a title, such as a CIA.
pub fn is_package(name: &str) -> bool {
    file_type::of(name).is_some_and(FileType::is_package)
}

pub fn is_homebrew(name: &str) -> bool {
    file_type::destination(name) == Some(Destination::Homebrew)
}

/// A DS game or tool, which TWiLight Menu++ may start.
pub fn is_ds_game(name: &str) -> bool {
    file_type::destination(name) == Some(Destination::DsSoftware)
}

/// Extra DS ending beyond the file-type table.
const DS_EXTRA: [&str; 1] = ["ids"];
/// Archive and disc ROM endings a core icon may start.
const ARCHIVE_ROMS: [&str; 8] = ["zip", "7z", "chd", "pbp", "cue", "iso", "cso", "m3u"];

/// A game file that a HOME Menu icon may start.
pub fn is_game_file(path: &str) -> bool {
    let name = paths::name(path);
    matches!(file_type::destination(name), Some(Destination::DsSoftware | Destination::DsiWare | Destination::GbaGame))
        || paths::has_extension(name, &DS_EXTRA)
        || System::ALL.into_iter().any(|system| system.holds(name))
        || paths::has_extension(name, &ARCHIVE_ROMS)
}

/// A playable audio file supported by the Music player.
pub fn is_playable_audio(name: &str) -> bool {
    matches!(music::Kind::of(name), music::Kind::Plays(_))
}

/// Installed once converted to CIA, such as a cartridge image.
pub fn needs_conversion(name: &str) -> bool {
    file_type::of(name).is_some_and(|known| known.install == Install::ConvertFirst)
}

/// The type's own name, such as "DS game".
pub fn named_type(name: &str) -> Option<Label> {
    match file_type::of(name)?.name {
        Name::Own(label) => Some(label),
        Name::Archive(_) | Name::Picture(_) | Name::Extension => None,
    }
}

pub fn of(entry: &Entry) -> FileKind {
    if entry.is_folder {
        return FileKind::Folder;
    }
    if is_playable_audio(&entry.name) {
        return FileKind::Audio;
    }
    match file_type::of(&entry.name).map(|known| known.kind) {
        Some(Kind::Package) => FileKind::Package,
        Some(Kind::Archive) => FileKind::Archive,
        Some(Kind::Picture) => FileKind::Picture,
        Some(Kind::Text) => FileKind::Text,
        Some(Kind::Audio) => FileKind::Audio,
        Some(Kind::File) | None => FileKind::Other,
    }
}

/// What A does: folders open, playable audio plays.
pub fn action(entry: &Entry) -> Option<Action> {
    if entry.is_folder {
        return Some(Action::Open);
    }
    if is_playable_audio(&entry.name) {
        return Some(Action::Play);
    }
    file_type::of(&entry.name)?.action
}

/// What A says for it, when anything.
pub fn primary(entry: &Entry) -> Option<Label> {
    Some(match action(entry)? {
        Action::Open => Label::ControlOpen,
        Action::Play => Label::ControlPlay,
        Action::Extract => Label::ControlExtract,
        Action::CopyTo if is_homebrew(&entry.name) => Label::ControlCopyTo3ds,
        // Game files go where their launcher's settings say.
        Action::Install | Action::CopyTo => Label::ControlInstall,
        Action::Convert => Label::ControlConvert,
    })
}

fn extension(name: &str) -> String {
    name.rsplit_once('.').map_or_default(|(_, extension)| extension.to_ascii_uppercase())
}

/// An archive's or picture's format, such as "JPEG".
pub fn format(name: &str) -> &'static str {
    file_type::of(name).and_then(FileType::format).unwrap_or_default()
}

/// Such as "7z archive" or "Folder".
pub fn type_label(entry: &Entry) -> String {
    if entry.is_folder {
        return language::string(Label::TypeFolder);
    }
    named_file(&entry.name)
}

/// The type of the file `name`, such as "7z archive".
pub fn named_file(name: &str) -> String {
    match file_type::of(name).map(|known| known.name) {
        Some(Name::Own(label)) => language::string(label),
        Some(Name::Archive(format)) => language::fill(Label::TypeArchive, &[format]),
        Some(Name::Picture(format)) => language::fill(Label::TypePicture, &[format]),
        Some(Name::Extension) | None => match extension(name).as_str() {
            "" => language::string(Label::TypeFile),
            other => language::fill(Label::TypeExtensionFile, &[other]),
        },
    }
}

/// Such as "1 item" or "14 items".
pub fn items(count: u64) -> String {
    language::counted(Label::CountItems, count as usize)
}

/// The one item's name, or how many there are.
pub fn name_or_count(paths: &[String]) -> String {
    Subject::of(paths).text(language::locale())
}

/// The question's line `label` about the file `name`.
pub fn naming(label: Label, name: &str) -> String {
    screens::naming_files(label, &[name], NameRoom::Heading, language::current())
}

/// Such as "1 file" or "14 files".
pub fn files(count: u64) -> String {
    language::counted(Label::CountFiles, count as usize)
}

/// A delete's count: files, or items with folders.
fn removed(transfer: &Transfer, count: u64) -> String {
    if transfer.has_folders() { items(count) } else { files(count) }
}

/// Such as "2 of 4 files", once the delete counted.
pub fn removed_of(transfer: &Transfer) -> Option<String> {
    let (done, total) = (transfer.items_done(), transfer.items_total());
    (total > 0)
        .then(|| language::fill(Label::PositionOf, &[&language::count(done.min(total)), &removed(transfer, total)]))
}

/// Such as "1 folder" or "14 folders".
pub fn folders(count: u64) -> String {
    language::counted(Label::CountFolders, count as usize)
}

/// Such as "1 package" or "14 packages".
pub fn packages(count: u64) -> String {
    language::counted(Label::CountPackages, count as usize)
}
