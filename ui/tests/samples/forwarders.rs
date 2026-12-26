//! Files questions before a forwarder's game moves or goes.

use ui::lang::Label;
use ui::model::{
    Acts, Bottom, BottomScreen, Command, FileInfo, FileKind, FilePanel, Key, Line, PanelEmpty, Prompt, Tone,
};

use super::browse_bottom::{asking, prompt};
use super::roms::icons_break;
use super::{dates, fill, language, own, text};

const GAME: &str = "Dash Karts DS (Europe).nds";

/// An item under the cursor in a DS games folder.
fn panel(kind: FileKind, name: &str, detail: &str) -> Bottom {
    let item = FileInfo {
        kind,
        name: own(name),
        position: own("3 of 9"),
        detail: dates::with(detail),
        facts: Vec::new(),
        preview: None,
    };
    Bottom::FilePanel(FilePanel {
        is_searched: false,
        item: Some(item),
        can_go_up: true,
        primary: None,
        is_primary_on: true,
        status: String::new(),
        status_tone: Tone::Muted,
        mini_player: None,
        acts: Acts::All,
        clipboard: String::new(),
        empty: PanelEmpty::Folder,
    })
}

/// Before a move or rename; only Y goes on.
fn warning(change: &str, icons: usize) -> Prompt {
    let line = icons_break(icons);
    let confirm = text(Label::NandContinue);
    let asked =
        prompt(&text(Label::PromptIconsTitle), change, &[(&line, Tone::Warn)], Vec::new(), Some((Key::Y, &confirm)));
    Prompt { cancel: Command::new(Key::B, text(Label::NandGoBack)), is_dangerous: true, ..asked }
}

/// Files' own delete question, saying what Undo does.
fn delete(title: &str, name: &str, lines: &[(&str, Tone)]) -> Prompt {
    let asked = prompt(title, name, lines, Vec::new(), Some((Key::Y, &text(Label::ButtonDelete))));
    Prompt { is_dangerous: true, cancel: Command::new(Key::B, text(Label::ButtonKeep)), ..asked }
}

/// Deletes, a move and a rename, most breaking icons.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let game = || panel(FileKind::Other, GAME, "32.0 MB · {2026-11-19}, 16:20");
    let counted = |label: Label, count: usize| language().locale().counted(label, count);
    let kept = [(&*counted(Label::PromptModsUndo, 1), Tone::Muted), (&icons_break(1), Tone::Warn)];
    let lost = [
        (&*fill(Label::PromptFrees, &["512.0 MB"]), Tone::Muted),
        (&*counted(Label::PromptModsForever, 1), Tone::Warn),
        (&icons_break(1), Tone::Warn),
    ];
    let unread = [(&*counted(Label::PromptModsUndo, 1), Tone::Muted), (&*text(Label::PromptIconsUnread), Tone::Muted)];
    let some = [(&*text(Label::PromptFolderOne), Tone::Bad), (&*counted(Label::PromptSomeForever, 1), Tone::Warn)];
    let one = text(Label::PromptDeleteTitle);
    let mut rename = warning("nds", 2);
    rename.lines.insert(0, Line::alone(fill(Label::PromptRenameNewName, &["ds"]), Tone::Plain));
    vec![
        ("browse-ask-delete-icon", asking(game(), delete(&one, GAME, &kept))),
        ("browse-ask-delete-icon-unread", asking(game(), delete(&one, GAME, &unread))),
        ("browse-ask-delete-lost", asking(game(), delete(&one, GAME, &lost))),
        (
            "browse-ask-delete-some",
            asking(game(), delete(&counted(Label::PromptDeleteMany, 2), "3ds, Notes.txt", &some)),
        ),
        ("browse-ask-move-icon", asking(game(), warning(&fill(Label::NandMove, &[GAME]), 1))),
        ("browse-ask-rename-icons", asking(panel(FileKind::Folder, "nds", "14 items"), rename)),
    ]
}
