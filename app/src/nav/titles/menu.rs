//! The selected row's actions, opened with A.

use server::ds::twilight;
use server::homebrew::standing::Standing;
use server::platform::{Media, Starts};
use server::retroarch;
use server::storage::saves::keeps_save;
use server::title_id;
use server::titles::Family;
use server::titles::ready::Readiness;
use ui::Label;
use ui::model::{Bottom, Key, List, Menu, MenuRow, Opens, Picker, Place, Tone};
use ui::screens::{MENU_WINDOW, NameRoom};

use super::launch::asked_name;
use super::launch_as::options::emulated_row;
use super::panel::PENDING;
use super::release::latest;
use super::uninstall::Sheet;
use super::{Origin, Page, State, export, homebrew, own_id, patching};
use crate::app::App;
use crate::language;
use crate::nav::files::card::{self, CardAction};
use crate::nav::{Ask, Effect, Frame, Keys, RowCursor};

/// The menu's rows, top to bottom.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    /// Opens Homebrew on the app, there to be updated.
    ShowInHomebrew,
    /// Opens Store on the game of its table.
    ShowInStore,
    /// Opens Files at the file, or at an icon's game.
    ShowInFiles,
    Properties,
    /// Switches Luma3DS's game patching after a question.
    GamePatching,
    /// Asks first: launching closes the app.
    Launch,
    /// Chooses how an emulated game launches or converts.
    LaunchAs,
    /// Asks first, then starts the game's core with no game.
    LaunchRetroArch,
    /// Asks what of the title to copy to the card.
    Export,
    /// Leads to the game's save data.
    SaveData,
    Uninstall,
    /// Asks first, then deletes the `.3dsx` file.
    Delete,
    /// Leads to the tickets, with their count.
    Tickets,
    /// The game card's game, refused.
    Install,
    SaveCci,
    ConvertCia,
    /// An icon's game file is gone: may the icon go?
    GameFile,
}

// Launch comes first on every kind of row.
const ROWS: [Row; 5] = [Row::Launch, Row::Properties, Row::Export, Row::Uninstall, Row::Tickets];
/// An SD card game's rows, with Save data.
const GAME_ROWS: [Row; 6] = [Row::Launch, Row::Properties, Row::SaveData, Row::Export, Row::Uninstall, Row::Tickets];
/// A `.3dsx` file's rows.
const HOMEBREW_ROWS: [Row; 4] = [Row::Launch, Row::ShowInFiles, Row::Properties, Row::Delete];
/// A FIRM file's rows.
const FILE_ROWS: [Row; 3] = [Row::Launch, Row::ShowInFiles, Row::Properties];
/// The rows of the game card's game.
const CARD_ROWS: [Row; 7] =
    [Row::Launch, Row::Properties, Row::Export, Row::Install, Row::SaveCci, Row::ConvertCia, Row::Tickets];
/// The running Luma3DS's rows.
const LUMA_ROWS: [Row; 3] = [Row::Launch, Row::GamePatching, Row::Properties];
/// A DS or GBA game file is uninstalled by deletion.
const ROM_ROWS: [Row; 4] = [Row::Launch, Row::ShowInFiles, Row::Properties, Row::Uninstall];
/// An older system's game file: Launch as, then RetroArch.
const RETRO_ROWS: [Row; 6] =
    [Row::Launch, Row::LaunchAs, Row::LaunchRetroArch, Row::ShowInFiles, Row::Properties, Row::Uninstall];

/// Whether title `id` can be jumped to.
fn can_start(id: u64) -> bool {
    title_id::is_launchable(id) || export::is_app(id)
}

/// What the actions may do now.
struct Offers {
    launch: bool,
    uninstall: bool,
    save_data: bool,
}

impl State {
    /// Whether its title is installed without its program.
    fn lacks_files(&self) -> bool {
        self.current().is_some_and(|family| family.readiness == Some(Readiness::NoFiles))
    }

    /// Nothing starts during an uninstall or from a stale list.
    fn offers(&self, app: &App) -> Offers {
        let own = own_id(app);
        let is_current = self.built.is_some_and(|built| built.turn == app.plat.titles_turn());
        let is_idle = self.removal.is_free() && self.can_launch_as() && is_current;
        let game = self.current().and_then(|family| family.base.as_ref());
        let starts_file = match self.current_row() {
            Some(server::titles::rows::Row::File { .. }) => true,
            Some(server::titles::rows::Row::Rom { rom, .. }) => twilight::starts(rom) || retroarch::starts(rom),
            _ => false,
        };
        let lacks_file = self.is_game_gone() || self.lacks_files();
        let is_launchable =
            starts_file || game.is_some_and(|game| can_start(game.id) && own != Some(game.id) && !lacks_file);
        let has_save = game.is_some_and(keeps_save);
        let is_removable = match self.current_row() {
            Some(server::titles::rows::Row::Title { family, .. }) => !family.picks(own).is_empty(),
            Some(server::titles::rows::Row::Rom { .. }) => true,
            Some(server::titles::rows::Row::File { file, .. }) => !homebrew::is_running(app, file),
            _ => false,
        };
        Offers { launch: is_idle && is_launchable, uninstall: is_idle && is_removable, save_data: is_idle && has_save }
    }

    /// Opens the menu on its first row.
    pub(super) fn open_menu(&mut self) {
        self.page = Page::Menu;
        self.action = Place::default();
    }

    /// How many tickets the selected family has, once read.
    pub(super) fn ticket_count(&self) -> Option<usize> {
        self.selected_family().and_then(|family| self.tickets.of(family)).map(<[_]>::len)
    }

    /// The game's title ID when listed in Store, not Homebrew.
    fn listed_game(&self) -> Option<u64> {
        if self.published().is_some() {
            return None;
        }
        let family = self.current()?;
        family.table.as_ref().is_some_and(|fact| server::store::games::KINDS.contains(&fact.kind)).then_some(family.id)
    }

    /// The rows that apply to the row under the cursor.
    fn menu_rows(&self) -> Vec<Row> {
        let (launch, rest) = self.kind_rows().split_at(1);
        let listed: &[Row] = if self.published().is_some() {
            &[Row::ShowInHomebrew]
        } else if self.listed_game().is_some() {
            &[Row::ShowInStore]
        } else {
            &[]
        };
        // An icon shows its game file, and its loss.
        let game: &[Row] = match self.current().and_then(Family::starts).filter(|starts| starts.card_path().is_some()) {
            Some(starts) if starts.is_there == Some(false) => &[Row::ShowInFiles, Row::GameFile],
            Some(_) => &[Row::ShowInFiles],
            None => &[],
        };
        let is_wrapped = self.current_row().is_some_and(|row| {
            matches!(row, server::titles::rows::Row::Title { .. }) && emulated_row(row, &[]).is_some()
        });
        let launch_as: &[Row] = if is_wrapped { &[Row::LaunchAs] } else { &[] };
        launch.iter().chain(launch_as).chain(listed).chain(game).chain(rest).copied().collect()
    }

    /// The rows of the kind of row under the cursor.
    fn kind_rows(&self) -> &'static [Row] {
        match self.current_row() {
            Some(server::titles::rows::Row::Rom { rom, .. }) if retroarch::starts(rom) => return &RETRO_ROWS,
            Some(server::titles::rows::Row::Rom { .. }) => return &ROM_ROWS,
            Some(server::titles::rows::Row::File { .. }) => return &HOMEBREW_ROWS,
            _ => {}
        }
        match (self.current_path(), self.current()) {
            (Some(_), _) => &FILE_ROWS,
            (None, Some(family)) if family.base.as_ref().is_some_and(|game| game.media == Some(Media::GameCard)) => {
                &CARD_ROWS
            }
            (None, Some(family)) if family.base.as_ref().is_some_and(keeps_save) => &GAME_ROWS,
            (None, Some(_)) => &ROWS,
            (None, None) => &LUMA_ROWS,
        }
    }

    /// The menu row under its cursor.
    fn menu_row(&self) -> Row {
        let rows = self.menu_rows();
        rows[self.action.cursor().min(rows.len() - 1)]
    }

    /// Whether the icon under the cursor lost its game file.
    pub(super) fn is_game_gone(&self) -> bool {
        self.current().and_then(Family::starts).is_some_and(|starts| starts.is_there == Some(false))
    }

    /// Show in Files opens the file, or an icon's game.
    fn shown_file(&self) -> Option<String> {
        let game = || self.current().and_then(Family::starts).and_then(Starts::card_path).map(str::to_string);
        self.current_path().map(str::to_string).or_else(game)
    }

    /// Whether `row` may act now.
    fn can(&self, app: &App, row: Row) -> bool {
        let offers = self.offers(app);
        match row {
            Row::ShowInFiles => !self.is_game_gone(),
            Row::ShowInHomebrew | Row::ShowInStore | Row::Properties | Row::GameFile => true,
            Row::GamePatching => patching::is_idle(self),
            Row::Launch | Row::LaunchRetroArch => offers.launch,
            Row::LaunchAs => offers.launch && self.has_launch_as(app),
            Row::Export => self.can_export(app),
            Row::Uninstall | Row::Delete => offers.uninstall,
            Row::SaveData => offers.save_data,
            Row::Tickets => self.ticket_count() != Some(0),
            Row::Install | Row::SaveCci | Row::ConvertCia => card::has_actions(app),
        }
    }

    /// Why `row` can never act on the cursor's row.
    fn flaw(&self, app: &App, row: Row) -> Option<Label> {
        match row {
            Row::Launch | Row::ShowInFiles if self.is_game_gone() => Some(Label::TitleLaunchNoFile),
            Row::Launch if self.lacks_files() => Some(Label::StoreStandingNoFiles),
            Row::Launch => self.launch_flaw(app),
            _ => None,
        }
    }

    /// Why Launch can never start the row.
    fn launch_flaw(&self, app: &App) -> Option<Label> {
        match self.current_row() {
            Some(server::titles::rows::Row::File { .. }) => return None,
            Some(server::titles::rows::Row::Rom { rom, .. }) => {
                return (!twilight::starts(rom) && !retroarch::starts(rom)).then_some(Label::TitleLaunchNoApp);
            }
            _ => {}
        }
        let game = self.current().and_then(|family| family.base.as_ref());
        match game {
            Some(game) if can_start(game.id) => {
                own_id(app).filter(|own| *own == game.id).map(|_| Label::TitleLaunchRunning)
            }
            _ => Some(Label::TitleLaunchNoApp),
        }
    }

    /// Whether the row under the cursor may act.
    pub(super) fn can_choose(&self, app: &App) -> bool {
        self.can(app, self.menu_row())
    }

    /// Asks whether the icon whose game file is gone goes.
    fn game_file_sheet(&self) -> Effect {
        let icon = self.card_icon(self.current_look());
        let sheet = self.current().and_then(|family| Sheet::of_icon(family, icon));
        sheet.map_or(Effect::None, |sheet| Effect::Ask(Ask::Uninstall(sheet)))
    }

    /// Closes the menu on the card's refusal.
    fn refuse(&mut self, frame: &Frame, action: CardAction) -> Effect {
        self.page = Page::Panel;
        card::refuse(frame.app, action)
    }

    /// A chooses, B goes back; a tap chooses its row.
    pub(super) fn menu_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        if keys.is_pressed(Key::B) {
            self.page = Page::Panel;
            return Effect::None;
        }
        let total = self.menu_rows().len();
        self.action.step(keys.up_down, total, MENU_WINDOW);
        self.action.scroll(keys.scroll, total, MENU_WINDOW);
        let mut act = keys.is_pressed(Key::A);
        // A switch flips at the first tap, as in Settings.
        if let Some(i) = keys.row.or(keys.switch) {
            self.action.tap(i, total, MENU_WINDOW);
            act = true;
        }
        let row = self.menu_row();
        if !act || !self.can(frame.app, row) {
            return Effect::None;
        }
        match row {
            Row::ShowInHomebrew => {
                let app = self.published().map(|(release, _)| release.name.clone());
                self.page = Page::Panel;
                return app.map_or(Effect::None, Effect::ShowInHomebrew);
            }
            Row::ShowInStore => {
                let id = self.listed_game();
                self.page = Page::Panel;
                return id.map_or(Effect::None, Effect::ShowInStore);
            }
            Row::ShowInFiles => {
                self.page = Page::Panel;
                return self.shown_file().map_or(Effect::None, Effect::ShowFile);
            }
            Row::GameFile => {
                self.page = Page::Panel;
                return self.game_file_sheet();
            }
            Row::Properties => self.open_properties(Origin::Menu),
            Row::GamePatching => return patching::choose(self, frame),
            Row::Launch => {
                self.page = Page::Panel;
                return self.launch(frame.app);
            }
            Row::LaunchAs => self.open_launch_as(frame.app),
            Row::LaunchRetroArch => {
                self.page = Page::Panel;
                return self.launch_retroarch(frame.app);
            }
            Row::Export => {
                self.page = Page::Panel;
                return self.ask_export();
            }
            Row::Uninstall | Row::Delete => {
                self.page = Page::Panel;
                return self.uninstall_sheet(frame);
            }
            Row::SaveData => self.open_save_data(frame.app),
            Row::Tickets => {
                self.page = Page::Tickets;
                self.tickets.cursor = RowCursor::default();
            }
            Row::Install => return self.refuse(frame, CardAction::Install),
            Row::SaveCci => return self.refuse(frame, CardAction::Save),
            Row::ConvertCia => return self.refuse(frame, CardAction::Convert),
        }
        Effect::None
    }

    /// Update with the newer version, else Show in Homebrew.
    fn homebrew_row(&self) -> MenuRow {
        let newer = self.published().filter(|(_, standing)| *standing == Standing::Outdated);
        let (name, value) = match newer {
            Some((release, _)) => (Label::StoreUpdate, latest(release).unwrap_or_default()),
            None => (Label::TitleShowInHomebrew, String::new()),
        };
        let name = language::string(name);
        MenuRow { name, value, note: String::new(), tone: Tone::Good, opens: Opens::Page, is_enabled: true }
    }

    pub(super) fn menu_bottom(&self, frame: &Frame) -> Bottom {
        self.menu_bottom_with(frame, None)
    }

    pub(super) fn menu_bottom_with(&self, frame: &Frame, picker: Option<Picker>) -> Bottom {
        let tickets = self.ticket_count().map_or_else(|| PENDING.to_string(), |count| language::count(count as u64));
        let row = |row: Row| {
            let (name, value, tone) = match row {
                Row::ShowInHomebrew => return self.homebrew_row(),
                Row::ShowInStore => (Label::TitleShowInStore, String::new(), Tone::Plain),
                Row::ShowInFiles => (Label::TitleShowInFiles, String::new(), Tone::Plain),
                Row::Properties => (Label::TitleProperties, String::new(), Tone::Plain),
                Row::GamePatching => return patching::menu_row(self, self.can(frame.app, row)),
                Row::Launch => (Label::TitleLaunch, String::new(), Tone::Plain),
                Row::LaunchAs => return self.launch_as_row(frame, self.can(frame.app, row)),
                Row::LaunchRetroArch => (Label::TitleLaunchRetroarch, String::new(), Tone::Plain),
                Row::Export => (Label::TitleExport, String::new(), Tone::Plain),
                Row::Uninstall => (Label::TitleUninstall, String::new(), Tone::Plain),
                Row::Delete => (Label::TitleDelete, String::new(), Tone::Plain),
                Row::SaveData => (Label::TitleSaveData, String::new(), Tone::Plain),
                Row::Tickets => (Label::TitleTickets, tickets.clone(), Tone::Muted),
                Row::Install => (Label::TitleInstall, String::new(), Tone::Plain),
                Row::SaveCci => (Label::TitleSaveCci, String::new(), Tone::Plain),
                Row::ConvertCia => (Label::TitleConvertCia, String::new(), Tone::Plain),
                Row::GameFile => (Label::TitleGameFile, language::string(Label::FactGameMissing), Tone::Warn),
            };
            // A row that cannot open says why beside its name.
            let flaw = self.flaw(frame.app, row);
            let (value, tone, opens) = match flaw {
                Some(why) => (language::string(why), Tone::Muted, Opens::Nothing),
                None => (value, tone, Opens::Page),
            };
            MenuRow {
                name: language::string(name),
                value,
                note: String::new(),
                tone,
                opens,
                is_enabled: self.can(frame.app, row),
            }
        };
        let listed = self.menu_rows();
        let rows: List<MenuRow> = self.action.list(listed.len(), MENU_WINDOW, |i| row(listed[i]));
        let note = language::string(Label::HeadOptions);
        let title = self.current_row().map_or_default(|row| {
            asked_name(row.name(), self.current_path().unwrap_or_default(), NameRoom::Title(&note))
        });
        Bottom::Menu(Menu {
            title,
            note,
            has_back: true,
            rows,
            shift: self.action.shift(listed.len(), MENU_WINDOW),
            actions: Vec::new(),
            header: None,
            picker,
        })
    }
}

#[cfg(test)]
mod tests;
