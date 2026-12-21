//! Files questions before a forwarder's game moves or goes.

use ui::lang::Label;
use ui::model::{Acts, Bottom, BottomScreen, Command, FileInfo, FileKind, FilePanel, Key, PanelEmpty, Prompt, Tone};

use super::browse_bottom::{asking, prompt};
use super::roms::icons_break;
use super::{dates, fill, own, text};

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

/// A delete, a move and a rename that break icons.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let game = || panel(FileKind::Other, GAME, "32.0 MB · {2026-11-19}, 16:20");
    let frees = fill(Label::PromptFrees, &["32.0 MB"]);
    let lines = [(frees.as_str(), Tone::Muted), (&icons_break(1), Tone::Warn)];
    let delete =
        prompt(&text(Label::PromptDeleteTitle), GAME, &lines, Vec::new(), Some((Key::Y, &text(Label::ButtonDelete))));
    let delete = Prompt { is_dangerous: true, cancel: Command::new(Key::B, text(Label::ButtonKeep)), ..delete };
    let rename = warning(&fill(Label::NandRename, &["nds", "ds"]), 2);
    vec![
        ("browse-ask-delete-icon", asking(game(), delete)),
        ("browse-ask-move-icon", asking(game(), warning(&fill(Label::NandMove, &[GAME]), 1))),
        ("browse-ask-rename-icons", asking(panel(FileKind::Folder, "nds", "14 items"), rename)),
    ]
}
