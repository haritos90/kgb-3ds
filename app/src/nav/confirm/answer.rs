//! What confirming, a second action and a choice do.

use server::files as jobs;
use server::platform::Power;
use server::state::Which;
use server::storage::{Change, Pace};
use server::toast::Toast;
use ui::model::Key;

use super::{Ask, held, leave_now, power};
use crate::app::App;
use crate::language;
use crate::nav::files::edit::Then;
use crate::nav::files::prompts::Undone;
use crate::nav::scan::Caller;
use crate::nav::store::adding::Adding;
use crate::nav::system::{Sweep, test_crash};
use crate::nav::when_done::{Leave, Words};
use crate::nav::{Flow, Nav, link};
use crate::remote::Source;

impl Nav {
    /// Makes a file change, or opens what it waits for.
    fn change(&mut self, app: &App, change: Change) {
        if let Some(ask) = self.files.start(app, change) {
            self.open(ask);
        }
    }

    /// A promise of the question holds, or nothing is deleted.
    fn delete(&mut self, app: &App, paths: Vec<String>, pace: Pace, undone: Undone) {
        if undone.is_promised() {
            return self.files.delete_kept(app, paths, pace);
        }
        self.change(app, Change::Delete { paths, pace });
    }

    /// After the icon warning: the title data one, then NAND's.
    fn break_icons(&mut self, app: &App, change: Change) {
        if let Some(ask) = self.files.after_icons(app, change) {
            self.open(ask);
        }
    }

    /// After the title data warning: NAND's unlock, or the change.
    fn change_title_data(&mut self, app: &App, change: Change) {
        if let Some(ask) = self.files.after_warning(app, change) {
            self.open(ask);
        }
    }

    /// Reads the open question's counts again; true when they moved.
    pub(in crate::nav) fn refresh_ask(&mut self, app: &App) -> bool {
        let is_changed = self.ask.as_mut().is_some_and(|ask| ask.refresh(app));
        if is_changed {
            self.ask_stamp = self.ask_stamp.wrapping_add(1);
            // A key pressed as a line appears confirms nothing.
            self.guard();
        }
        is_changed
    }

    /// Saves the open text, or what its save waits for.
    fn save_text(&mut self, app: &App, then: Option<Then>, is_replacing: bool) {
        if let Some(ask) = self.files.save_text(app, then, is_replacing) {
            self.open(ask);
        }
    }

    /// Leaves the app, unless work runs or playlists are unsaved.
    pub(in crate::nav) fn exit(&mut self, app: &App, source: Source) -> Flow {
        if source != Source::Console {
            return Flow::Exit;
        }
        if app.state.is_closing() || app.plat.has_power() {
            self.music.stay_open();
            return Flow::Stay;
        }
        if let Some(hold) = held(app, Leave::Exit) {
            self.open(hold);
            return Flow::Stay;
        }
        if self.music.holds_closing(app) { Flow::Stay } else { Flow::Exit }
    }

    #[optimize(size)]
    pub(in crate::nav) fn confirm(&mut self, app: &mut App, ask: Ask) -> Flow {
        match ask {
            // A with nothing ticked does nothing.
            Ask::Uninstall(sheet) if !sheet.has_ticks() => self.ask = Some(Ask::Uninstall(sheet)),
            Ask::Uninstall(sheet) => self.titles.uninstall(app, sheet),
            Ask::Launch(launch) => {
                if let Some(outcome) = self.launching.confirm(app, launch, self.titles.plays()) {
                    self.apply_launch(app, outcome);
                }
            }
            Ask::GamePatching { is_on, expected } => self.titles.set_game_patching(app, *expected, is_on),
            Ask::GamePatchingDone { .. } => match held(app, Leave::Restart) {
                Some(hold) => self.open(hold),
                None => power(app, Power::Reboot),
            },
            Ask::Export(export) if export.wanted.is_empty() => self.ask = Some(Ask::Export(export)),
            Ask::Export(export) => self.titles.export(app, export),
            Ask::Restore(restore) => self.titles.restore(app, restore),
            Ask::Delete { paths, weight, undone, .. } if jobs::is_long(weight) => {
                self.open(Ask::DeleteLong { paths, weight, undone });
            }
            Ask::Delete { paths, undone, .. } => self.delete(app, paths, Pace::Short, undone),
            Ask::DeleteLong { paths, undone, .. } => self.delete(app, paths, Pace::Background, undone),
            Ask::Install { paths, deletes_source: remove, .. } => {
                self.change(app, Change::Install { paths, deletes_source: remove });
            }
            Ask::Extract { path, how, .. } => self.change(app, Change::Extract { archive: path, how }),
            Ask::New { .. } => {
                let line = self.files.name_new(true);
                self.open_line(line);
            }
            Ask::Clash(clash) => self.change(app, clash.confirmed()),
            // One button only, which cancels.
            Ask::Blocked { .. } | Ask::BlockedThen { .. } => {}
            Ask::CancelJob { id, .. } => app.cancel(Which::One(id), self.files.source),
            Ask::DeleteDownload { id, .. } => app.delete_download(id),
            Ask::ForgetUndo { id, tickets, .. } => {
                let warned = if tickets > 0 { server::undo::Warned::OfTickets } else { server::undo::Warned::No };
                crate::undo::forget(app, id, warned);
            }
            Ask::ShrinkUndo { entry, value, .. } => {
                self.system.set_asked(&app.wanted(&app.state.settings()), entry, value);
            }
            ask @ (Ask::CancelUpdate
            | Ask::CancelAll
            | Ask::StopServer { .. }
            | Ask::Hold { .. }
            | Ask::WhenDone(_)
            | Ask::Restart(_)
            | Ask::Release(_)
            | Ask::Power(_)
            | Ask::Pending(_)
            | Ask::Sweep(_)
            | Ask::TestCrash
            | Ask::EnableNand
            | Ask::SignOutAll
            | Ask::ChangeTitleData(_)
            | Ask::BreakIcons { .. }
            | Ask::Unlock(_)
            | Ask::LinkFrom { .. }
            | Ask::AddStore(_)
            | Ask::InstallLinks { .. }
            | Ask::SaveChanges(_)
            | Ask::ReplaceChanged(_)
            | Ask::EditNand(_)
            | Ask::DeletePlaylist { .. }
            | Ask::Store(_)) => return self.confirm_other(app, ask),
        }
        Flow::Stay
    }

    fn confirm_other(&mut self, app: &mut App, ask: Ask) -> Flow {
        match ask {
            Ask::CancelUpdate => app.cancel(Which::Installs { all: false }, self.files.source),
            Ask::CancelAll => app.cancel(Which::Every, self.files.source),
            Ask::StopServer { .. } => {
                if app.should_serve {
                    app.toggle();
                }
            }
            Ask::Hold { leave, .. } | Ask::WhenDone(leave) => {
                self.plan.set(Some(leave));
                return Flow::Note(leave.planned());
            }
            Ask::Restart(restart) => return restart.confirm(app),
            Ask::Release(_) => self.install_release(app),
            Ask::Power(action) => power(app, action),
            Ask::Pending(_) => self.system.clear_pending(app),
            Ask::Sweep(sweep) => {
                if let Some(next) = self.system.confirm_sweep(app, sweep) {
                    self.open(next);
                }
            }
            Ask::EnableNand => self.system.allow_nand(&app.wanted(&app.state.settings())),
            Ask::SignOutAll => {
                let ended = app.state.sign_out_all() as u64;
                app.refusals.toast(Toast::SignedOut, &[&language::count(ended)]);
            }
            Ask::ChangeTitleData(change) => self.change_title_data(app, change),
            Ask::BreakIcons { change, .. } => self.break_icons(app, change),
            // Their own input confirms them.
            ask @ (Ask::Unlock(_)
            | Ask::Store(_)
            | Ask::LinkFrom { .. }
            | Ask::AddStore(Adding::From)
            | Ask::TestCrash) => {
                self.ask = Some(ask);
            }
            Ask::AddStore(Adding::This(link)) => {
                if let Some(refused) = self.store.add(app, &link) {
                    self.open(refused);
                }
            }
            Ask::InstallLinks { links } => link::install(app, &links, self.linking.clone()),
            Ask::SaveChanges(unsaved) => self.save_text(app, Some(unsaved.then()), false),
            Ask::ReplaceChanged(changed) => self.save_text(app, changed.then(), true),
            Ask::EditNand(entering) => self.files.enter_edit(entering),
            Ask::DeletePlaylist { id, .. } => self.music.confirm_delete_playlist(app, &id),
            _ => {}
        }
        Flow::Stay
    }

    /// The prompt's second action, by its own key.
    pub(in crate::nav) fn alternate(&mut self, app: &mut App, ask: Ask) -> Flow {
        match ask {
            Ask::New { .. } => {
                let line = self.files.name_new(false);
                self.open_line(line);
                Flow::Stay
            }
            Ask::Clash(clash) => {
                self.change(app, clash.skipped());
                Flow::Stay
            }
            Ask::DeleteLong { paths, undone, .. } => {
                self.delete(app, paths, Pace::Foreground, undone);
                Flow::Stay
            }
            Ask::Hold { leave, jobs, .. } => {
                // Closing first, as on exit: a link keeps its download.
                app.state.begin_closing();
                app.state.cancel_installs(true);
                jobs.iter().for_each(|transfer| {
                    app.state.cancel(transfer.id());
                });
                leave_now(app, leave)
            }
            Ask::Restart(restart) => {
                restart.now(app);
                Flow::Stay
            }
            Ask::Release(_) => self.delete_release(app),
            Ask::SaveChanges(unsaved) => {
                self.files.leave_edit();
                match unsaved.then() {
                    Then::Close => Flow::Stay,
                    Then::Exit => self.exit(app, Source::Console),
                }
            }
            // X keeps the purchases; the other tickets go.
            Ask::Sweep(Sweep::Purchases { plain, .. }) if !plain.is_empty() => {
                self.system.remove_tickets(app, plain);
                Flow::Stay
            }
            other => {
                self.ask = Some(other);
                Flow::Stay
            }
        }
    }

    /// A choice button, pressed by its `key`.
    pub(in crate::nav) fn chosen(&mut self, app: &App, ask: Ask, key: Key) -> Flow {
        match (ask, key) {
            (Ask::LinkFrom { .. }, link::SCAN) => {
                self.open_scan(app, Caller::RemoteInstall);
                Flow::Stay
            }
            (Ask::LinkFrom { .. }, link::TYPE) => {
                self.is_typing_link = true;
                self.open_line(link::line());
                Flow::Stay
            }
            (Ask::AddStore(Adding::From), link::SCAN) => {
                self.open_scan(app, Caller::AddStore);
                Flow::Stay
            }
            (Ask::AddStore(Adding::From), link::TYPE) => {
                let line = self.store.ask_link();
                self.open_line(line);
                Flow::Stay
            }
            (Ask::LinkFrom { last: Some(links) }, link::LAST) => {
                self.open(link::entry(app, &links));
                Flow::Stay
            }
            (Ask::TestCrash, test_crash::WORKER | test_crash::SCREEN) => {
                if let Some(refused) = test_crash::answer(app, key) {
                    self.open(refused);
                }
                Flow::Stay
            }
            (other, _) => {
                self.ask = Some(other);
                Flow::Stay
            }
        }
    }
}
