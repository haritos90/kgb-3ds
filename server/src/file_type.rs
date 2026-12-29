//! Every file type the app knows, one row each.

use lang::Label;

use crate::paths;
use crate::platform::Package;

/// Its group in lists, which also picks its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Package,
    Archive,
    Picture,
    Text,
    Audio,
    File,
}

/// What a type is called.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Name {
    /// A name of its own, such as "DS game".
    Own(Label),
    /// Such as "7z archive".
    Archive(&'static str),
    /// Such as "JPEG picture".
    Picture(&'static str),
    /// Such as "TXT file".
    Extension,
}

/// What A does to it on the console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    Play,
    Install,
    Extract,
    /// Copies it where an install places it.
    CopyTo,
    /// Makes an installable package of it.
    Convert,
}

/// What shows it on the console.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Viewer {
    Picture,
    Text,
    Dump,
    /// Counts its contents before extracting.
    Archive(Format),
}

/// What an install does with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Install {
    /// Installed as a title, also from the card.
    Title(Package),
    /// Stored where its launcher looks.
    Placed(Destination),
    /// Refused until converted to CIA.
    ConvertFirst,
    Refused,
}

/// Where a placed file goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    /// `/3ds`, or its folder of the same name.
    Homebrew,
    /// DS games, or DSiWare when its header says so.
    DsSoftware,
    DsiWare,
    /// The saves folder beside its game.
    DsSave,
    /// open_agb_firm's folder.
    GbaGame,
}

/// One type: its extensions and how the app treats it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileType {
    /// Lowercase, without the dot.
    pub extensions: &'static [&'static str],
    pub name: Name,
    pub kind: Kind,
    pub action: Option<Action>,
    pub viewer: Option<Viewer>,
    pub install: Install,
}

/// A file only kept; every row starts from it.
const FILE: FileType = FileType {
    extensions: &[],
    name: Name::Extension,
    kind: Kind::File,
    action: None,
    viewer: None,
    install: Install::Refused,
};
const PACKAGE: FileType = FileType { kind: Kind::Package, action: Some(Action::Install), ..FILE };
const PLACED: FileType = FileType { action: Some(Action::CopyTo), ..FILE };
const ARCHIVE: FileType = FileType { kind: Kind::Archive, action: Some(Action::Extract), ..FILE };
const PICTURE: FileType =
    FileType { kind: Kind::Picture, action: Some(Action::Open), viewer: Some(Viewer::Picture), ..FILE };
const TEXT: FileType = FileType { kind: Kind::Text, action: Some(Action::Open), viewer: Some(Viewer::Text), ..FILE };
const AUDIO: FileType = FileType { kind: Kind::Audio, action: Some(Action::Play), ..FILE };

/// Every known type; an extension appears once.
pub const TYPES: &[FileType] = &[
    FileType {
        extensions: &["cia"],
        name: Name::Own(Label::TypeCiaPackage),
        install: Install::Title(Package::Cia),
        ..PACKAGE
    },
    FileType {
        extensions: &["tik"],
        name: Name::Own(Label::FilesTicket),
        install: Install::Title(Package::Ticket),
        ..PACKAGE
    },
    FileType {
        extensions: &["3ds", "cci"],
        name: Name::Own(Label::FilesCartridgeImage),
        action: Some(Action::Convert),
        install: Install::ConvertFirst,
        ..PACKAGE
    },
    FileType {
        extensions: &["3dsx"],
        name: Name::Own(Label::TypeHomebrew),
        kind: Kind::Package,
        install: Install::Placed(Destination::Homebrew),
        ..PLACED
    },
    FileType {
        extensions: &["nds", "srl"],
        name: Name::Own(Label::FilesDsGame),
        install: Install::Placed(Destination::DsSoftware),
        ..PLACED
    },
    FileType {
        extensions: &["dsi"],
        name: Name::Own(Label::FilesDsGame),
        install: Install::Placed(Destination::DsiWare),
        ..PLACED
    },
    FileType {
        extensions: &["gba"],
        name: Name::Own(Label::FilesGbaGame),
        install: Install::Placed(Destination::GbaGame),
        ..PLACED
    },
    FileType { extensions: &["sav"], install: Install::Placed(Destination::DsSave), ..PLACED },
    FileType {
        extensions: &["zip"],
        name: Name::Archive("ZIP"),
        viewer: Some(Viewer::Archive(Format::Zip)),
        ..ARCHIVE
    },
    FileType {
        extensions: &["7z"],
        name: Name::Archive("7z"),
        viewer: Some(Viewer::Archive(Format::SevenZip)),
        ..ARCHIVE
    },
    FileType {
        extensions: &["rar"],
        name: Name::Archive("RAR"),
        viewer: Some(Viewer::Archive(Format::Rar)),
        ..ARCHIVE
    },
    FileType { extensions: &["bmp"], name: Name::Picture("BMP"), ..PICTURE },
    FileType { extensions: &["gif"], name: Name::Picture("GIF"), ..PICTURE },
    FileType { extensions: &["jpg", "jpeg", "mpo"], name: Name::Picture("JPEG"), ..PICTURE },
    FileType { extensions: &["png"], name: Name::Picture("PNG"), ..PICTURE },
    FileType { extensions: &["log", "txt", "ini", "cfg", "json", "xml", "md", "csv", "info"], ..TEXT },
    FileType { extensions: &["mp3", "wav", "flac", "ogg", "oga"], ..AUDIO },
    FileType {
        extensions: &["dmp"],
        name: Name::Own(Label::FilesCrashDump),
        action: Some(Action::Open),
        viewer: Some(Viewer::Dump),
        ..FILE
    },
    FileType { extensions: &["firm"], name: Name::Own(Label::FilesFirmware), ..FILE },
];

impl FileType {
    /// The package it installs as.
    pub fn package(&self) -> Option<Package> {
        match self.install {
            Install::Title(package) => Some(package),
            Install::Placed(_) | Install::ConvertFirst | Install::Refused => None,
        }
    }

    /// Where an install and A place it.
    pub fn destination(&self) -> Option<Destination> {
        match self.install {
            Install::Placed(destination) => Some(destination),
            Install::Title(_) | Install::ConvertFirst | Install::Refused => None,
        }
    }

    /// Whether an install takes it.
    pub fn is_accepted(&self) -> bool {
        self.is_package() || self.destination().is_some()
    }

    /// Whether it installs as a title.
    pub fn is_package(&self) -> bool {
        self.package().is_some()
    }

    /// The format that unpacks it.
    pub fn archive(&self) -> Option<Format> {
        match self.viewer {
            Some(Viewer::Archive(format)) => Some(format),
            Some(Viewer::Picture | Viewer::Text | Viewer::Dump) | None => None,
        }
    }

    /// An archive's or picture's format, such as "JPEG".
    pub fn format(&self) -> Option<&'static str> {
        match self.name {
            Name::Archive(format) | Name::Picture(format) => Some(format),
            Name::Own(_) | Name::Extension => None,
        }
    }
}

/// The type a file's name says.
pub fn of(name: &str) -> Option<&'static FileType> {
    TYPES.iter().find(|known| paths::has_extension(name, known.extensions))
}

/// Where an install and A place `name`, if anywhere.
pub fn destination(name: &str) -> Option<Destination> {
    of(name)?.destination()
}

/// The extensions of the types `matching` picks, in table order.
pub fn extensions(matching: impl Fn(&FileType) -> bool) -> std::vec::IntoIter<&'static str> {
    let mut out = Vec::new();
    for known in TYPES {
        if matching(known) {
            out.extend_from_slice(known.extensions);
        }
    }
    out.into_iter()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Zip,
    SevenZip,
    Rar,
}

impl Format {
    /// The format a file's name promises.
    pub fn of(name: &str) -> Option<Format> {
        of(name)?.archive()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn each_extension_is_lowercase_and_listed_once() {
        let all: Vec<&str> = extensions(|_| true).collect();
        let unique: BTreeSet<&str> = all.iter().copied().collect();
        assert_eq!(unique.len(), all.len());
        assert!(all.iter().all(|extension| !extension.is_empty()
            && !extension.contains('.')
            && *extension == extension.to_ascii_lowercase()));
    }

    #[test]
    fn every_action_has_what_it_needs() {
        for known in TYPES {
            let fits = match known.action {
                Some(Action::Open) => matches!(known.viewer, Some(Viewer::Picture | Viewer::Text | Viewer::Dump)),
                Some(Action::Play) => known.kind == Kind::Audio,
                Some(Action::Extract) => known.archive().is_some(),
                Some(Action::Install) => known.is_package(),
                Some(Action::Convert) => known.install == Install::ConvertFirst,
                Some(Action::CopyTo) => known.destination().is_some(),
                None => known.viewer.is_none() && !known.is_accepted(),
            };
            assert!(fits, "{:?}", known.extensions);
            assert!(!known.is_package() || known.action == Some(Action::Install), "{:?}", known.extensions);
            assert!(known.destination().is_none() || known.action == Some(Action::CopyTo), "{:?}", known.extensions);
        }
    }

    #[test]
    fn names_find_their_type_in_any_case() {
        assert_eq!(of("Game.CIA").and_then(FileType::package), Some(Package::Cia));
        assert_eq!(of("/roms/a.b.Rar").and_then(FileType::archive), Some(Format::Rar));
        assert_eq!(of("Photo.JPEG").and_then(FileType::format), Some("JPEG"));
        assert_eq!(of("crash.dmp").and_then(|known| known.viewer), Some(Viewer::Dump));
        assert_eq!(of("Racer.3ds").map(|known| known.install), Some(Install::ConvertFirst));
        assert_eq!(of("Racer.CCI").and_then(|known| known.action), Some(Action::Convert));
        assert_eq!(destination("Ware.DSI"), Some(Destination::DsiWare));
        assert!(of("png").is_none() && of("a.tar").is_none() && of("dir.png/file").is_none());
        assert!(of("Photo.JPG").is_some_and(|known| known.viewer == Some(Viewer::Picture)));
        // The 3DS camera's own files open as their first picture.
        assert_eq!(of("HNI_0001.MPO").and_then(FileType::format), Some("JPEG"));
        assert!(of("HNI_0001.MPO").is_some_and(|known| known.viewer == Some(Viewer::Picture)));
        assert!(of("Song.MP3").is_some_and(|known| known.kind == Kind::Audio && known.action == Some(Action::Play)));
        assert!(of("clip.wav").is_some_and(|known| known.kind == Kind::Audio && known.action == Some(Action::Play)));
        assert!(
            of("lossless.FLAC").is_some_and(|known| known.kind == Kind::Audio && known.action == Some(Action::Play))
        );
        assert!(of("stream.ogg").is_some_and(|known| known.kind == Kind::Audio && known.action == Some(Action::Play)));
        assert!(of("audio.OGA").is_some_and(|known| known.kind == Kind::Audio && known.action == Some(Action::Play)));
    }

    #[test]
    fn install_takes_packages_and_placed_files() {
        let accepted: Vec<&str> = extensions(FileType::is_accepted).collect();
        assert_eq!(accepted, ["cia", "tik", "3dsx", "nds", "srl", "dsi", "gba", "sav"]);
        assert_eq!(extensions(FileType::is_package).collect::<Vec<_>>(), ["cia", "tik"]);
    }

    /// The extensions a passage names in backticks, such as `.cia`.
    fn named(text: &str) -> BTreeSet<&str> {
        text.split('`').skip(1).step_by(2).filter_map(|quoted| quoted.strip_prefix('.')).collect()
    }

    #[test]
    fn the_readme_names_exactly_the_install_types() {
        let readme = include_str!("../../README.md");
        let accepted: BTreeSet<&str> = extensions(FileType::is_accepted).collect();
        let summary = readme.lines().find(|line| line.starts_with("- Install ") && line.contains("`.cia`")).unwrap();
        assert_eq!(named(summary), accepted);
        let list = readme.split("## Install files and games").nth(1).unwrap();
        let list = list.split("\n### ").next().unwrap();
        let listed = list.split("\n- ").filter(|item| !item.contains("refused")).flat_map(named).collect();
        assert_eq!(accepted, listed);
    }
}
