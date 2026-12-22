//! The storage list above each top: NAND, cards, save data.

use std::sync::Arc;

use server::card::FOLDER_ENTRIES_MAX;
use server::games::Facts;
use server::platform::{Fs, Space};
use server::region;
use server::storage::Storage;
use server::titles::dsiware;
use server::undo;
use ui::Label;
use ui::model::{
    Acts, Fact, FileEntry, FileInfo, FileKind, FileList, FilePanel, Focus, Icon, Key, PREVIEW_HEIGHT, Preview, Tone,
};
use ui::screens::FILE_LIST_ROWS;

use super::panel::{fact, version_text};
use super::{Effect, Frame, Keys, Page, State, card, kinds};
use crate::app::App;
use crate::language;
use crate::nav::{Lane, RowCursor};
use crate::platform::{Inserted, Slot};

/// A large icon's side; its middle rows fill the preview.
const ICON_SIDE: usize = 48;

/// The game card as last seen, and its icon fitted.
struct Card {
    inserted: Arc<Inserted>,
    preview: Option<Preview>,
}

/// How many games Save data lists, for one title list.
#[derive(Clone, Copy)]
struct Games {
    count: usize,
    /// The title list's turn they were counted in.
    turn: u32,
}

/// What a background room read found.
enum RoomRead {
    /// Every storage's room and the undo space size.
    All { rooms: [Option<Space>; Storage::ALL.len()], undo: Option<u64> },
    /// One NAND storage's room, after listing a folder.
    One(Storage, Option<Space>),
}

/// Room work waiting for the lane to finish.
#[derive(Clone, Copy)]
enum RoomAsk {
    All { has_undo: bool },
    One(Storage),
}

/// The list's cursor, each storage's room, the game card.
#[derive(Default)]
pub struct Shelf {
    cursor: RowCursor,
    rooms: [Option<Space>; Storage::ALL.len()],
    card: Option<Card>,
    /// What the undo space holds; none while off.
    undo: Option<u64>,
    /// Save data's room line; none until counted.
    games: Option<Games>,
    /// Counts the games off the screen thread.
    counting: Lane<Option<Games>>,
    /// Reads storage room and undo size off-thread.
    rooms_lane: Lane<(u32, RoomRead)>,
    /// Room work queued while `rooms_lane` runs.
    rooms_ask: Option<RoomAsk>,
    /// Counts room asks, so a late read is dropped.
    rooms_turn: u32,
}

fn index(storage: Storage) -> usize {
    Storage::ALL.iter().position(|each| *each == storage).unwrap_or(0)
}

/// Its name in the current language.
pub fn name(storage: Storage) -> &'static str {
    language::text(storage.label())
}

fn kind(storage: Storage) -> FileKind {
    match storage {
        Storage::Sd => FileKind::Card,
        Storage::CtrNand | Storage::TwlNand => FileKind::Nand,
        Storage::GameCard | Storage::Saves => FileKind::GameCard,
    }
}

fn detail(storage: Storage) -> &'static str {
    language::text(match storage {
        Storage::Sd => Label::StorageSdDetail,
        Storage::CtrNand => Label::StorageCtrNandDetail,
        Storage::TwlNand => Label::StorageTwlNandDetail,
        Storage::GameCard => Label::StorageGameCard,
        Storage::Saves => Label::StorageSavesDetail,
    })
}

/// Such as "1 game" or "14 games".
fn games(count: usize) -> String {
    language::counted(Label::StorageSavesGames, count)
}

fn size(bytes: u64) -> String {
    language::size(bytes)
}

/// What the undo space holds, read off the screen thread.
fn undo_bytes(fs: &dyn Fs, state: &server::state::State) -> Option<u64> {
    let entries = undo::entries(fs, state).ok()?;
    Some(entries.iter().map(undo::Entry::bytes).sum())
}

/// The large icon's middle rows, as the preview fits them.
fn icon_preview(icon: &Icon) -> Option<Preview> {
    let cut = (ICON_SIDE - PREVIEW_HEIGHT) / 2;
    let rows = icon.get(cut * ICON_SIDE..(ICON_SIDE - cut) * ICON_SIDE).filter(|_| icon.len() == ICON_SIDE * ICON_SIDE);
    rows.map(|rows| Preview { width: ICON_SIDE, rows: rows.into() })
}

/// "3DS card" or "DS card".
fn card_kind(card: &Inserted) -> &'static str {
    language::text(if card.slot == Slot::Twl { Label::StorageDsCard } else { Label::Storage3dsCard })
}

/// The game's name, else the kind of card.
pub(super) fn card_name(card: &Inserted) -> String {
    let name = card.meta.as_ref().map(|meta| meta.name.clone()).filter(|name| !name.is_empty());
    name.unwrap_or_else(|| card_kind(card).to_string())
}

/// Product, version and size; a DS card's publisher.
fn card_facts(table: &Facts, card: &Inserted) -> Vec<Fact> {
    let plain = |label: Label, value: String| fact(label, value, Tone::Plain);
    if let Some(title) = &card.title {
        let product = Some(title.product.clone()).filter(|code| !code.is_empty());
        let product = product.map(|code| plain(Label::FactProduct, code));
        let version = plain(Label::FactVersion, version_text(table, (title.id, &title.product), title.version));
        let bytes = Some(title.size).filter(|bytes| *bytes > 0);
        let size = plain(Label::FactSize, bytes.map_or_else(|| language::UNKNOWN.to_string(), size));
        return product.into_iter().chain([version, size]).collect();
    }
    let publisher = card.meta.as_ref().map(|meta| meta.publisher.clone()).filter(|name| !name.is_empty());
    publisher.map(|name| plain(Label::FactPublisher, name)).into_iter().collect()
}

/// Such as "3DS card · 0004000000086300 · USA".
fn card_detail(card: &Inserted) -> String {
    let id = card.title.as_ref().map(|title| format!("{:016X}", title.id));
    let product = card.title.as_ref().map(|title| title.product.as_str()).filter(|code| !code.is_empty());
    let region = region::label(card.meta.as_ref().map(|meta| meta.region), product);
    let parts = [id, region].into_iter().flatten();
    parts.fold(card_kind(card).to_string(), |line, part| language::fill(Label::FilesSummary, &[&line, &part]))
}

impl Shelf {
    /// Follows the slot; each card's icon is fitted once.
    fn follow(&mut self, app: &App) {
        let now = app.plat.game_card();
        let same = match (&self.card, &now) {
            (Some(card), Some(now)) => Arc::ptr_eq(&card.inserted, now),
            (None, None) => true,
            _ => false,
        };
        if !same {
            self.card = now.map(|inserted| {
                let preview = inserted.meta.as_ref().and_then(|meta| icon_preview(&meta.large));
                Card { inserted, preview }
            });
        }
    }

    /// The storages listed: NAND while on, a card while inserted.
    fn shown(&self, frame: &Frame) -> Vec<Storage> {
        let is_listed = |storage: &Storage| match storage {
            Storage::Sd => true,
            Storage::CtrNand | Storage::TwlNand => frame.settings.has_nand_access(),
            Storage::GameCard => self.card.is_some(),
            Storage::Saves => frame.app.storages.has(Storage::Saves),
        };
        Storage::ALL.into_iter().filter(is_listed).collect()
    }

    /// Counts Save data's games unless counted for these titles.
    fn count_games(&mut self, app: &App) {
        let turn = app.plat.listing().turn();
        // Until titles are listed, no game shows.
        let is_unlisted = !app.plat.listed(&mut |_| ());
        if is_unlisted || self.games.is_some_and(|games| games.turn == turn) || !self.counting.is_free() {
            return;
        }
        let fs: Arc<dyn Fs> = app.storages.clone();
        let job = move || {
            let count = server::card::count(fs.as_ref(), Storage::Saves.root(), FOLDER_ENTRIES_MAX).ok();
            count.map(|count| Games { count, turn })
        };
        self.counting.start(app, job);
    }

    /// Takes the games once counted.
    fn take_games(&mut self) {
        if let Some(counted) = self.counting.take() {
            self.games = counted.or(self.games);
        }
    }

    /// Schedules a room read off the screen thread.
    fn ask_rooms(&mut self, app: &App, ask: RoomAsk) {
        self.rooms_turn = self.rooms_turn.wrapping_add(1);
        self.rooms_ask = Some(ask);
        self.take_rooms(app);
    }

    /// Takes a finished room read and starts any waiting one.
    fn take_rooms(&mut self, app: &App) {
        self.apply_rooms();
        if !self.rooms_lane.is_free() {
            return;
        }
        let Some(ask) = self.rooms_ask.take() else { return };
        let turn = self.rooms_turn;
        let (storages, state) = (app.storages.clone(), app.state.clone());
        let job = move || {
            let read = match ask {
                RoomAsk::All { has_undo } => {
                    let rooms = Storage::ALL.map(|storage| storages.space_of(storage).ok());
                    let undo = has_undo.then(|| undo_bytes(storages.as_ref(), &state)).flatten();
                    RoomRead::All { rooms, undo }
                }
                RoomAsk::One(storage) => RoomRead::One(storage, storages.space_of(storage).ok()),
            };
            (turn, read)
        };
        if self.rooms_lane.start(app, job) {
            self.apply_rooms();
        } else {
            self.rooms_ask = Some(ask);
        }
    }

    fn apply_rooms(&mut self) {
        let Some((turn, read)) = self.rooms_lane.take() else { return };
        if turn != self.rooms_turn {
            return;
        }
        match read {
            RoomRead::All { rooms, undo } => (self.rooms, self.undo) = (rooms, undo),
            RoomRead::One(storage, space) => self.rooms[index(storage)] = space,
        }
    }

    /// The room of `storage`, falling back to status readings.
    fn room_of(&self, frame: &Frame, storage: Storage) -> Option<Space> {
        self.rooms[index(storage)].or(match storage {
            Storage::Sd => frame.status.sd,
            Storage::CtrNand => frame.status.nand,
            _ => None,
        })
    }

    /// A row's right column: room, card or games.
    fn room_line(&self, frame: &Frame, storage: Storage) -> String {
        let free = |space: Space| language::fill(Label::StorageFreeOf, &[&size(space.free), &size(space.total)]);
        match (&self.card, storage) {
            (Some(card), Storage::GameCard) => card_name(&card.inserted),
            (_, Storage::Saves) => self.games.map_or_default(|found| games(found.count)),
            _ => self.room_of(frame, storage).map_or_default(free),
        }
    }

    /// Free and total room, the undo space; Save data's games.
    fn facts(&self, frame: &Frame, storage: Storage) -> Vec<Fact> {
        let plain = |label: Label, value: String| fact(label, value, Tone::Plain);
        if storage == Storage::Saves {
            return self.games.map(|found| plain(Label::FactContains, games(found.count))).into_iter().collect();
        }
        let count = if storage == Storage::TwlNand {
            let mut found = None;
            frame.app.plat.listed(&mut |titles| found = dsiware::count(titles, &[]));
            found.map(|count| {
                let now = language::count(count.now as u64);
                let limit = language::count(dsiware::HOME_MENU_LIMIT as u64);
                plain(Label::TitleTypeDsiware, language::fill(Label::AmountOf, &[&now, &limit]))
            })
        } else {
            None
        };
        let room = self.room_of(frame, storage).map_or_else(Vec::new, |space| {
            let undo = self.undo.filter(|_| storage == Storage::Sd && undo::limit(&frame.settings) > 0);
            let facts = [plain(Label::FactFree, size(space.free)), plain(Label::FactTotal, size(space.total))];
            facts.into_iter().chain(undo.map(|bytes| plain(Label::FactUndo, size(bytes)))).collect()
        });
        room.into_iter().chain(count).collect()
    }

    /// Keeps the storage cursor fitted as storages come or go.
    pub(super) fn fit(&mut self, frame: &Frame) {
        self.cursor.fit(self.shown(frame).len(), FILE_LIST_ROWS);
    }

    /// The storage at the cursor.
    fn chosen(&self, frame: &Frame) -> (usize, Storage, usize) {
        let shown = self.shown(frame);
        let at = self.cursor.cursor().min(shown.len() - 1);
        (at, shown[at], shown.len())
    }
}

impl State {
    /// The room of `storage`; the SD card's read each second.
    pub(super) fn room(&self, frame: &Frame, storage: Storage) -> Option<Space> {
        match storage {
            Storage::Sd => frame.status.sd.or_else(|| self.shelf.room_of(frame, Storage::Sd)),
            other => self.shelf.room_of(frame, other),
        }
    }

    /// Notes the room shown: a NAND part's, Save data's games.
    pub(super) fn note_room(&mut self, app: &App) {
        match Storage::of(&self.dir) {
            Some(storage) if storage.is_nand() => {
                self.shelf.ask_rooms(app, RoomAsk::One(storage));
            }
            Some(Storage::Saves) if self.dir == Storage::Saves.root() => {
                let turn = app.plat.listing().turn();
                self.shelf.games = Some(Games { count: self.entries.len(), turn });
            }
            _ => {}
        }
    }

    /// Takes what the storage list read meanwhile.
    pub(super) fn take_counted(&mut self, app: &App) {
        self.shelf.take_games();
        self.shelf.take_rooms(app);
    }

    /// Follows the game card in and out of the slot.
    pub(super) fn follow_card(&mut self, app: &App) {
        self.shelf.follow(app);
    }

    /// Whether A opens the storage at the cursor.
    pub(super) fn shelf_opens(&self, frame: &Frame) -> bool {
        let (_, storage, _) = self.shelf.chosen(frame);
        frame.app.storages.has(storage)
    }

    /// Whether X opens the card's actions.
    fn shelf_acts(&self, frame: &Frame) -> bool {
        let (_, storage, _) = self.shelf.chosen(frame);
        storage == Storage::GameCard && card::has_actions(frame.app)
    }

    /// Whether the list shows more than the SD card.
    fn has_shelf(&self, frame: &Frame) -> bool {
        !self.is_choosing && self.shelf.shown(frame).len() > 1
    }

    /// B: up a folder, or from a top to storages.
    pub(super) fn go_up(&mut self, frame: &Frame) {
        let top = Storage::ALL.into_iter().find(|storage| storage.root() == self.dir);
        match top {
            None => {
                let left = server::paths::name(&self.dir).to_string();
                self.open_folder(server::paths::parent(&self.dir).to_string());
                self.select = Some(left);
            }
            Some(storage) if self.has_shelf(frame) => {
                let shown = self.shelf.shown(frame);
                let at = shown.iter().position(|each| *each == storage).unwrap_or(0);
                self.shelf.cursor.jump(at, shown.len(), FILE_LIST_ROWS);
                if let Some(sd) = frame.status.sd {
                    self.shelf.rooms[index(Storage::Sd)] = Some(sd);
                }
                if let Some(nand) = frame.status.nand {
                    self.shelf.rooms[index(Storage::CtrNand)] = Some(nand);
                }
                let has_undo = undo::limit(&frame.settings) > 0;
                if !has_undo {
                    self.shelf.undo = None;
                }
                self.shelf.ask_rooms(frame.app, RoomAsk::All { has_undo });
                self.shelf.count_games(frame.app);
                self.folder_turn = self.folder_turn.wrapping_add(1);
                self.page = Page::Storages;
            }
            Some(_) => {}
        }
    }

    /// Whether B leaves the folder on screen.
    pub(super) fn can_go_up(&self, frame: &Frame) -> bool {
        self.dir != "/" || self.has_shelf(frame)
    }

    /// To the SD card's top once a storage is gone.
    pub(super) fn keep_in_reach(&mut self, frame: &Frame) {
        let storages = &frame.app.storages;
        let lost_list = self.page == Page::Storages && !self.has_shelf(frame);
        if lost_list || !storages.reaches(&self.dir) {
            self.open_folder("/".to_string());
        }
        // Items copied from NAND or a card go with it.
        let is_stale = |paths: &[String]| paths.iter().any(|path| !storages.reaches(path));
        if self.manager.clipboard.as_ref().is_some_and(|clip| is_stale(&clip.paths)) {
            self.manager.clipboard = None;
        }
    }

    /// The pad moves, A opens; no ticks and no actions.
    pub(super) fn shelf_input(&mut self, frame: &Frame, keys: &Keys) -> Effect {
        let total = self.shelf.shown(frame).len();
        self.shelf.cursor.step(keys.up_down, total, FILE_LIST_ROWS);
        self.shelf.cursor.page(keys.side, total, FILE_LIST_ROWS);
        if keys.is_pressed(Key::A) && self.shelf_opens(frame) {
            let (_, storage, _) = self.shelf.chosen(frame);
            self.open_folder(storage.root().to_string());
        } else if keys.is_pressed(Key::X) && self.shelf_acts(frame) {
            self.page = Page::Card { cursor: 0 };
        }
        Effect::None
    }

    pub(super) fn shelf_list(&self, frame: &Frame) -> FileList {
        let shown = self.shelf.shown(frame);
        let row = |i: usize| {
            let storage = shown[i];
            let meta = self.shelf.room_line(frame, storage);
            FileEntry { kind: kind(storage), name: name(storage).into(), meta, date: String::new(), is_marked: false }
        };
        FileList {
            search: String::new(),
            crumbs: vec![language::text(Label::StorageList).to_string()],
            summary: kinds::items(shown.len() as u64),
            summary_tone: Tone::Muted,
            is_busy: false,
            storage: None,
            focus: if self.page == Page::Storages { Focus::None } else { self.focus() },
            has_ticks: true,
            rows: self.shelf.cursor.list(shown.len(), FILE_LIST_ROWS, row),
        }
    }

    pub(super) fn shelf_panel(&self, frame: &Frame) -> FilePanel {
        let (at, storage, total) = self.shelf.chosen(frame);
        let position =
            language::fill(Label::PositionOf, &[&language::count(at as u64 + 1), &language::count(total as u64)]);
        let info = match (&self.shelf.card, storage) {
            (Some(card), Storage::GameCard) => FileInfo {
                kind: FileKind::GameCard,
                name: card_name(&card.inserted),
                position,
                detail: card_detail(&card.inserted),
                facts: card_facts(&frame.app.plat.title_facts(), &card.inserted),
                preview: card.preview.clone(),
            },
            _ => FileInfo {
                kind: kind(storage),
                name: name(storage).to_string(),
                position,
                detail: detail(storage).to_string(),
                facts: self.shelf.facts(frame, storage),
                preview: None,
            },
        };
        let primary = self.shelf_opens(frame).then_some(Label::ControlOpen);
        let nand = frame.settings.has_nand_access();
        FilePanel {
            is_searched: false,
            item: Some(info),
            can_go_up: false,
            primary: primary.map(language::string),
            is_primary_on: true,
            status: if nand { language::text(Label::NandEnabled).to_string() } else { String::new() },
            status_tone: Tone::Bad,
            mini_player: None,
            acts: if self.shelf_acts(frame) { Acts::Options } else { Acts::None },
            clipboard: self.clipboard_text(),
            empty: ui::model::PanelEmpty::Folder,
        }
    }
}

#[cfg(test)]
mod tests;
