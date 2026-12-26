//! What a refused press says, and the prompts it opens.

use ui::lang::Label;
use ui::model::{BottomScreen, Tone};

use super::browse_bottom::{archive_panel, asking, package_panel, prompt};
use super::picture::Noted;
use super::{browse, browse_bottom, convert};

/// Each refusal's toast over the screen it is pressed on.
pub fn noted() -> Vec<(&'static str, Noted)> {
    let top = browse::tops().into_iter().find(|(name, _)| *name == "browse").unwrap().1;
    let bottom = browse_bottom::bottoms().into_iter().find(|(name, _)| *name == "browse-panel").unwrap().1;
    let said = |label: Label, value: &str, tone: Tone| Noted {
        top: top.clone(),
        bottom: bottom.clone(),
        text: super::fill(label, &[value]),
        tone,
    };
    let settings = Noted {
        top: super::tops().into_iter().find(|(name, _)| *name == "settings").unwrap().1,
        bottom: super::bottoms().into_iter().find(|(name, _)| *name == "settings").unwrap().1,
        text: super::fill(Label::ToastPasswordNotMade, &["no random numbers from the console"]),
        tone: Tone::Bad,
    };
    let waits = Noted {
        top: super::tops().into_iter().find(|(name, _)| *name == "home-installing").unwrap().1,
        bottom: super::bottoms().into_iter().find(|(name, _)| *name == "home-installing").unwrap().1,
        text: super::fill(Label::ToastButtonsWait, &[]),
        tone: Tone::Warn,
    };
    let store = Noted {
        top: super::tops().into_iter().find(|(name, _)| *name == "store-list").unwrap().1,
        bottom: super::bottoms().into_iter().find(|(name, _)| *name == "store-panel").unwrap().1,
        text: super::fill(Label::ToastNothingToInstall, &[]),
        tone: Tone::Plain,
    };
    let listed = |label: Label, value: &str| Noted {
        top: super::tops().into_iter().find(|(name, _)| *name == "music-playlists").unwrap().1,
        bottom: super::bottoms().into_iter().find(|(name, _)| *name == "music-playlists").unwrap().1,
        text: super::fill(label, &[value]),
        tone: Tone::Bad,
    };
    let long = "Moonlit Keep - Symphony of the Dusk (USA) [T-En by Gemini v1.1].cia";
    vec![
        ("browse-refused-folder-missing", said(Label::ToastFolderMissing, "/roms/gba/translations", Tone::Bad)),
        ("browse-refused-rename", said(Label::ToastNotRenamed, "exists already", Tone::Bad)),
        ("browse-refused-create", said(Label::ToastNotCreated, "exists already", Tone::Bad)),
        ("browse-refused-nand-change", said(Label::ToastNotChanged, "NAND access off", Tone::Bad)),
        ("browse-refused-queued", said(Label::ToastQueuedAlready, long, Tone::Warn)),
        ("browse-refused-copy", said(Label::ToastNotCopied, "already in place", Tone::Bad)),
        ("browse-refused-settings", said(Label::ToastNotCopied, "settings.ini holds the app password", Tone::Bad)),
        ("browse-refused-convert", said(Label::ToastNotConverted, "already running", Tone::Bad)),
        ("browse-refused-thread", said(Label::ToastNotStarted, "no thread free", Tone::Bad)),
        ("browse-refused-open", said(Label::ToastNotOpened, "no thread free", Tone::Bad)),
        ("browse-refused-listing", said(Label::ToastFolderNotRead, "operation failed", Tone::Bad)),
        ("browse-refused-playlists", said(Label::ToastPlaylistsNotSaved, "file too large", Tone::Bad)),
        ("music-refused-playlist", listed(Label::ToastNotCreated, "playlists made by a later version")),
        ("music-refused-favorite", listed(Label::ToastNotChanged, "playlists made by a later version")),
        ("music-refused-full", listed(Label::ToastNotCreated, "no room for another playlist")),
        ("music-refused-song", listed(Label::ToastNotChanged, "the playlist is full")),
        ("music-refused-gone", listed(Label::ToastNotOpened, "not found")),
        ("browse-refused-undo-nothing", said(Label::ToastNothingToUndo, "", Tone::Plain)),
        ("browse-refused-undo", said(Label::ToastNotUndone, "no longer in the undo space", Tone::Bad)),
        ("settings-refused-pins", settings),
        ("store-nothing-to-install", store),
        ("home-buttons-wait", waits),
    ]
}

/// The prompts a refusal opens.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let install = [("This version is already installed", Tone::Plain), ("Install another version", Tone::Muted)];
    let folder = [("Not on the SD card", Tone::Plain), ("Check the path", Tone::Muted)];
    let certificates = [("Console certificates not found", Tone::Plain), ("Build the CIA in GodMode9", Tone::Muted)];
    let convert_page = convert::page("/roms/3ds", "Dash Karts 7.cia", "1.0 GB", 0).body;
    vec![
        (
            "browse-refused-install",
            asking(package_panel(), prompt("Cannot install", "Checkpoint.cia", &install, Vec::new(), None)),
        ),
        (
            "convert-page-refused-folder",
            asking(convert_page.clone(), prompt("Cannot use folder", "/ctrnand/data", &folder, Vec::new(), None)),
        ),
        (
            "convert-page-refused-certificates",
            asking(convert_page, prompt("Cannot convert", convert::IMAGE, &certificates, Vec::new(), None)),
        ),
        (
            "browse-refused-unreadable",
            asking(archive_panel(), prompt("Cannot read file", "Themes.7z", &[], Vec::new(), None)),
        ),
    ]
}
