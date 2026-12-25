//! What a watching page's presses may do.

use server::mirror::ConsoleOnly;
use server::toast::Toast;
use ui::Label;
use ui::model::controls::home;
use ui::model::{Bottom, CONFIRM_KEY, Key, Tab, Top};

use super::confirm::Ask;
use super::files::edit::{DISCARD, Then};
use super::store::adding::Adding;
use super::{Flow, Frame, Keys, Nav, files, link};
use crate::app::App;
use crate::language;
use crate::remote::Source;
use crate::view::View;

/// Keys that move or go back, allowed on any screen.
const MOVES: [Key; 5] = [Key::Up, Key::Down, Key::B, Key::L, Key::R];
/// Lock, NAND and Debug settings stay the console's.
const KEPT_SETTINGS: [Label; 6] = [
    Label::SettingPin,
    Label::SettingSignOutAll,
    Label::SettingAppPassword,
    Label::SettingNewAppPassword,
    Label::SettingNandAccess,
    Label::SettingDebugOptions,
];

fn is_kept_setting(name: &str) -> bool {
    KEPT_SETTINGS.iter().any(|label| language::text(*label) == name)
}

/// Whether answering `ask` with `keys` stays with the console.
#[deny(clippy::wildcard_enum_match_arm, reason = "each new prompt needs its own answer")]
fn keeps(ask: &Ask, keys: &Keys) -> bool {
    match ask {
        // Lost for good: titles, files, saves, undo space, icons, tickets.
        Ask::Uninstall(_)
        | Ask::Sweep(_)
        | Ask::Delete { .. }
        | Ask::DeleteLong { .. }
        | Ask::DeletePlaylist { .. }
        | Ask::Restore(_)
        | Ask::ForgetUndo { .. }
        | Ask::DeleteDownload { .. }
        | Ask::ShrinkUndo { .. }
        | Ask::Pending(_)
        | Ask::BreakIcons { .. }
        | Ask::ChangeTitleData(_)
        // Each ends the app or server, cutting off the page.
        | Ask::Launch(_)
        | Ask::StopServer { .. }
        | Ask::Hold { .. }
        | Ask::WhenDone(_)
        | Ask::Restart(_)
        | Ask::Release(_)
        | Ask::Power(_)
        | Ask::TestCrash
        // Signing every browser out cuts off the page too.
        | Ask::SignOutAll
        | Ask::GamePatchingDone { .. }
        // NAND, and a title's own files, stay at the console.
        | Ask::EnableNand
        | Ask::Unlock(_)
        | Ask::EditNand(_)
        | Ask::Export(_) => true,
        Ask::Install { deletes_source, .. } => *deletes_source,
        Ask::Store(sheet) => sheet.is_for_console(),
        // Discard drops the text; leaving cuts off the page.
        Ask::SaveChanges(unsaved) => unsaved.then() == Then::Exit || keys.is_pressed(DISCARD),
        // Without the undo space, the other version is lost.
        Ask::ReplaceChanged(changed) => !changed.keeps_old() || changed.then() == Some(Then::Exit),
        // The app trusts its own files as it starts.
        Ask::Clash(clash) => {
            let loses = clash.loses_old() && keys.is_pressed(CONFIRM_KEY);
            loses || clash.places_kept() || clash.takes_from_nand()
        }
        Ask::Extract { how, .. } => how.deletes_after,
        // One byte of the settings file, kept for undo.
        Ask::GamePatching { .. }
        | Ask::New { .. }
        | Ask::Blocked { .. }
        | Ask::BlockedThen { .. }
        | Ask::CancelJob { .. }
        | Ask::CancelUpdate
        | Ask::CancelAll
        | Ask::LinkFrom { .. }
        | Ask::AddStore(_)
        | Ask::InstallLinks { .. } => false,
    }
}

/// Whether B on `ask` decides something for the console.
fn cancel_decides(ask: &Ask) -> bool {
    match ask {
        Ask::Store(sheet) => sheet.asks_console(),
        Ask::Release(release) => release.is_declinable(),
        Ask::Restart(restart) => restart.reopens_nand(),
        Ask::SaveChanges(unsaved) => unsaved.is_raised(),
        _ => false,
    }
}

/// Whether flipping tick `row` makes `ask` lose something.
fn arms(ask: &Ask, row: usize) -> bool {
    match (ask, row) {
        (Ask::Install { deletes_source: is_armed, .. }, 0) => !is_armed,
        (Ask::Extract { how, .. }, 1) => !how.deletes_after,
        (Ask::Clash(clash), 0) => clash.is_lost && clash.keeps_both,
        _ => false,
    }
}

impl Nav {
    /// Hands `keys` on; a page's are judged before and after.
    pub fn handle(&mut self, app: &mut App, view: &View, keys: &Keys) -> Flow {
        self.file_lists().for_each(|files| files.source = keys.source);
        self.follow_holder(app);
        let flow = if keys.source == Source::Console {
            self.handle_keys(app, view, keys)
        } else if !self.keeps_keys(app, view, keys) {
            match self.handle_keys(app, view, keys) {
                // A page cannot start the app nor see that keyboard.
                Flow::Exit | Flow::Type(_) => {
                    app.refusals.toast(Toast::ConsoleOnly, &[]);
                    Flow::Stay
                }
                flow => flow,
            }
        } else {
            app.refusals.toast(Toast::ConsoleOnly, &[]);
            Flow::Stay
        };
        self.follow_holder(app);
        if self.active_marquee_key(app).is_none() {
            self.music.reset_marquee();
        }
        flow
    }

    /// Files, and each folder chooser while it is open.
    pub(super) fn file_lists(&mut self) -> impl Iterator<Item = &mut files::State> {
        let choosers = [self.system.chooser_files(), self.music.chooser_files()];
        choosers.into_iter().flatten().chain([&mut *self.files])
    }

    /// Whether `keys` would open the camera or type a link.
    fn picks_link(&mut self, app: &App, keys: &Keys) -> bool {
        if !matches!(self.ask, Some(Ask::LinkFrom { .. } | Ask::AddStore(Adding::From))) {
            return false;
        }
        let pressed =
            self.prompt(app.state.is_writing()).and_then(|own| self.choice_pressed(own.choice_buttons(), keys));
        matches!(pressed, Some(link::SCAN | link::TYPE))
    }

    /// Whether `keys` would tick what makes the prompt lose something.
    fn arms_prompt(&mut self, app: &App, keys: &Keys) -> bool {
        let ticked = self.prompt(app.state.is_writing()).and_then(|prompt| self.ticked(&prompt, keys));
        let flipped = ticked.filter(|(_, is_flipped)| *is_flipped);
        flipped.is_some_and(|(row, _)| self.ask.as_ref().is_some_and(|ask| arms(ask, row)))
    }

    /// Whether the page's `keys` must stay on the console now.
    fn keeps_keys(&mut self, app: &App, view: &View, keys: &Keys) -> bool {
        if self.console_only() != ConsoleOnly::None {
            return true;
        }
        // Unseen text: a move may finish a waiting vim command.
        if self.ask.is_none() && self.hides_editor() && self.files.is_vim_waiting() && !keys.only(&[]) {
            return true;
        }
        if keys.is_pressed(Key::B) && self.ask.as_ref().is_some_and(cancel_decides) {
            return true;
        }
        // B is Stop here, and a way back everywhere else.
        if self.stops_server(app, view, keys) {
            return true;
        }
        if keys.only(&MOVES) {
            return false;
        }
        let is_kept = self.ask.as_ref().is_some_and(|ask| keeps(ask, keys));
        if is_kept || self.arms_prompt(app, keys) || self.picks_link(app, keys) {
            return true;
        }
        let (top, bottom) = self.screens(&Frame::new(app, view));
        let withheld = self.withheld(&top, &bottom);
        let setting = matches!(&top.body, Top::Setting(help) if is_kept_setting(&help.name));
        let tapped = |at: usize| matches!(&bottom.body, Bottom::Menu(menu) if menu.rows.rows.get(at).is_some_and(|row| is_kept_setting(&row.name)));
        let is_tapped = [keys.row, keys.switch].into_iter().flatten().any(tapped);
        // An open prompt takes the screen's keys.
        let is_bare = self.ask.is_none();
        let ids = is_bare && self.tab == Tab::System && matches!(top.body, Top::Facts(_)) && keys.is_pressed(Key::X);
        withheld.top || withheld.bottom || setting || is_tapped || ids
    }

    /// Whether `keys` stop the server and close no list.
    fn stops_server(&mut self, app: &App, view: &View, keys: &Keys) -> bool {
        let is_asked = self.tab == Tab::Home && keys.is_pressed(home::SERVER) && app.should_serve;
        is_asked
            && self.ask.is_none()
            && matches!(self.screens(&Frame::new(app, view)).1.body, Bottom::Home(tab) if tab.picker.is_none())
    }
}

#[cfg(test)]
mod tests;
