//! Screens kept from watching pages, and console-only moments.

use server::mirror::{ConsoleOnly, Withheld};
use server::paths;
use server::storage::{is_on_nand, is_settings, is_undo, secret_at};
use ui::Label;
use ui::model::{Bottom, BottomScreen, SettingHelp, Tab, Top, TopScreen, Unlock};

use self::starred::Reads;
use super::files::places::Places;
use super::{Ask, Nav};
use crate::language;

pub mod starred;

/// The setting whose card shows a secret; no row does.
const SECRET_CARD: Label = Label::SettingNewAppPassword;

/// Whether a screen may reach a watching page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Sent,
    Withheld,
}

/// What two drawn screens may give away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Judged {
    /// The screens kept from watching pages.
    pub withheld: Withheld,
    /// What pictures star in their open text.
    pub reads: Reads,
}

impl Judged {
    /// Before any judging: everything is kept back.
    pub const UNKNOWN: Judged = Judged { withheld: Withheld { top: true, bottom: true }, reads: Reads::Settings };
}

/// Whether the card shows a secret.
fn shows_secret(card: &SettingHelp) -> bool {
    card.name == language::text(SECRET_CARD)
}

fn verdict(is_withheld: bool) -> Verdict {
    if is_withheld { Verdict::Withheld } else { Verdict::Sent }
}

#[deny(clippy::wildcard_enum_match_arm, reason = "each new screen model needs its own verdict")]
fn top_verdict(top: &Top) -> Verdict {
    match top {
        Top::Setting(card) => verdict(shows_secret(card)),
        // Each ticket's own ID, tied to its purchase.
        Top::Tickets(_)
        // The camera's picture never leaves the console.
        | Top::Scan(_) => Verdict::Withheld,
        // Console-only lines keep the Log screen from watching pages.
        Top::Log(log) => verdict(log.lines.rows.iter().any(|line| line.is_console_only)),
        // Home's PINs and console-only log lines are covered where drawn.
        Top::Home(_)
        // The QR code's time left; the code itself is below.
        | Top::Code(_)
        | Top::Files(_)
        | Top::Titles(_)
        | Top::Store(_)
        | Top::AddedStore(_)
        | Top::Text(_)
        | Top::Properties(_)
        | Top::Dump(_)
        | Top::Jobs(_)
        | Top::System(_)
        | Top::Debug(_)
        | Top::Notice(_)
        // A file's text; withheld with Files when its file is.
        | Top::Editor(_)
        | Top::Reader(_)
        | Top::Picture(_)
        | Top::Facts(_)
        | Top::Pad(_)
        | Top::Monitor(_)
        | Top::Readings(_)
        | Top::Setup(_)
        | Top::FontTest
        | Top::Playing(_) => Verdict::Sent,
    }
}

#[deny(clippy::wildcard_enum_match_arm, reason = "each new screen model needs its own verdict")]
fn bottom_verdict(bottom: &Bottom) -> Verdict {
    match bottom {
        // The pad lights each digit as it is typed.
        Bottom::Unlock(Unlock::Pin(_))
        // This console's device ID and the eShop account.
        | Bottom::TicketPanel(_)
        // The code signs a browser in.
        | Bottom::Qr(_)
        // What the camera is asked to look for.
        | Bottom::Scan(_) => Verdict::Withheld,
        Bottom::Menu(_)
        | Bottom::Unlock(Unlock::Sequence(_))
        | Bottom::Home(_)
        | Bottom::FilePanel(_)
        | Bottom::TitlePanel(_)
        | Bottom::StorePanel(_)
        | Bottom::AddedStore(_)
        | Bottom::JobPanel(_)
        | Bottom::Grid(_)
        | Bottom::Properties(_)
        | Bottom::Picture(_)
        | Bottom::Pager(_)
        | Bottom::Notice(_)
        | Bottom::Log(_)
        | Bottom::Pad(_)
        | Bottom::Clocks(_)
        | Bottom::Reader(_)
        // Words from the file; withheld with the top.
        | Bottom::Keyboard(_)
        | Bottom::Setup(_)
        | Bottom::Shot(_)
        | Bottom::Player(_) => Verdict::Sent,
    }
}

/// Whether a file being read may hold a secret.
fn reads_secret(places: &Places) -> bool {
    places.read.iter().any(|path| secret_at(path).is_some() || is_undo(path))
}

/// Whether Files shows NAND or undo space, or reads secrets.
fn files_secret(places: &Places) -> bool {
    let is_hidden = |path: &str| is_on_nand(path) || is_undo(path);
    let is_picked = places.picked.iter().any(|name| is_undo(&paths::join(places.dir, name)));
    reads_secret(places) || is_picked || is_hidden(places.dir) || places.next.is_some_and(is_hidden)
}

impl Nav {
    /// What `top` and `bottom` may give away.
    pub fn judged(&self, top: &TopScreen, bottom: &BottomScreen) -> Judged {
        let places = self.files.places();
        let reads = match self.tab {
            Tab::Files if places.read.iter().any(|path| is_settings(path)) => Reads::Settings,
            Tab::Files if reads_secret(&places) => Reads::Pins,
            _ if self.reads_secret_log() => Reads::Pins,
            _ => Reads::Nothing,
        };
        Judged { withheld: self.withheld(top, bottom), reads }
    }

    /// Whether the log's reader holds a console-only line.
    fn reads_secret_log(&self) -> bool {
        self.tab == Tab::System && self.system.hides_log_reader()
    }

    /// The screens of `top` and `bottom` kept from watching pages.
    pub fn withheld(&self, top: &TopScreen, bottom: &BottomScreen) -> Withheld {
        let files = self.tab == Tab::Files && files_secret(&self.files.places());
        let ids = matches!(top.body, Top::Facts(_)) && self.system.shows_ids();
        let log_reader = self.reads_secret_log();
        Withheld {
            top: files || ids || log_reader || top_verdict(&top.body) == Verdict::Withheld,
            bottom: files || log_reader || bottom_verdict(&bottom.body) == Verdict::Withheld,
        }
    }

    /// Whether the open editor's text is kept from pages.
    pub(super) fn hides_editor(&self) -> bool {
        self.is_editing() && files_secret(&self.files.places())
    }

    /// Why presses from a page would be refused now.
    pub fn console_only(&self) -> ConsoleOnly {
        if self.scan.is_open() {
            ConsoleOnly::Scanning
        } else if matches!(self.ask, Some(Ask::Unlock(_))) {
            ConsoleOnly::NandPin
        } else if self.is_testing() {
            ConsoleOnly::ButtonTest
        } else {
            ConsoleOnly::None
        }
    }
}

#[cfg(test)]
mod tests;
