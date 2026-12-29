//! Retro Store catalog state, background loader, shelves, and cross-platform bookmarks.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Instant;

use server::state::Note;
use server::store::catalog::sync::WebFetcher;
use server::store::catalog::sync::loader::{PlatformBundle, PlatformLoad, load_platform_catalog, stop_on};
use server::store::catalog::{
    BookmarkKey, Bookmarks, CatalogEntryRef, Query, ShelfId, ShelfKind, ShelfSummary, StorePlatform, StoreSort,
};
use server::store::extras::collections::Collection;
use ui::model::{FactGroup, GameDetail, StoreCheck, StoreRow};
use ui::screens::STORE_LIST_ROWS;

use super::retro_marks::BookmarkSync;
use super::search::Before;
use super::{Chosen, platforms, retro_card};
use crate::app::App;
use crate::language;
use crate::nav::RowCursor;
use crate::nav::lane::Lane;

static RETRO_TURN: AtomicU32 = AtomicU32::new(0);

/// Monotonic turn bumped on retro catalog load transitions.
pub fn turn() -> u32 {
    RETRO_TURN.load(Ordering::Acquire)
}

fn bump_turn() {
    RETRO_TURN.fetch_add(1, Ordering::Release);
}

/// Active shelf on a retro platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RetroShelf {
    Catalog(ShelfId),
    PlayLater,
}

impl Default for RetroShelf {
    fn default() -> RetroShelf {
        RetroShelf::Catalog(ShelfId::All)
    }
}

enum LoadState {
    Idle,
    Loading(StorePlatform),
    Ready(Box<PlatformBundle>),
    NotDownloaded(StorePlatform),
    Offline(StorePlatform),
    Failed(StorePlatform),
}

/// Retro platform catalog view and shared cross-platform Play later bookmarks.
pub struct Retro {
    platform: StorePlatform,
    pub chosen: Chosen,
    pub sort: StoreSort,
    pub shelf: RetroShelf,
    state: LoadState,
    /// Status badge while refreshing an already-cached table.
    refresh: Option<StoreCheck>,
    refresh_turn: u32,
    load_gen: u64,
    lane: Lane<(u64, StorePlatform, PlatformLoad)>,
    stop: Arc<AtomicBool>,
    results: Vec<usize>,
    shelves: Vec<ShelfSummary>,
    shelf_counts: Vec<usize>,
    later_count: usize,
    selected_key: Option<String>,
    bm: BookmarkSync,
}

impl Default for Retro {
    fn default() -> Retro {
        Retro {
            platform: StorePlatform::ThreeDs,
            chosen: Chosen::default(),
            sort: StoreSort::Popular,
            shelf: RetroShelf::default(),
            state: LoadState::Idle,
            refresh: None,
            refresh_turn: platforms::catalog_refresh_turn(),
            load_gen: 0,
            lane: Lane::default(),
            stop: Arc::default(),
            results: Vec::new(),
            shelves: Vec::new(),
            shelf_counts: Vec::new(),
            later_count: 0,
            selected_key: None,
            bm: BookmarkSync::default(),
        }
    }
}

impl Retro {
    pub fn platform(&self) -> StorePlatform {
        self.platform
    }

    pub fn is_retro(&self) -> bool {
        !self.platform.uses_native_kgg5()
    }

    pub fn bookmarks(&self) -> &Bookmarks {
        self.bm.set()
    }

    pub fn until(&self) -> Option<Instant> {
        self.bm.until(self.is_retro())
    }

    #[optimize(size)]
    pub fn set_platform(&mut self, platform: StorePlatform) {
        if self.platform == platform {
            return;
        }
        self.stop.store(true, Ordering::Release);
        self.load_gen = self.load_gen.wrapping_add(1);
        self.platform = platform;
        self.shelf = RetroShelf::default();
        self.chosen.search.clear();
        self.chosen.cursor = RowCursor::default();
        self.selected_key = None;
        self.refresh = None;
        self.shelves.clear();
        self.state = LoadState::Idle;
        self.sync_empty_counts();
        bump_turn();
    }

    /// Cancels any active catalog load when leaving Store.
    #[optimize(size)]
    pub fn cancel_load(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.load_gen = self.load_gen.wrapping_add(1);
        let cleared_refresh = self.refresh.take().is_some();
        let cleared_loading = matches!(self.state, LoadState::Loading(_));
        if cleared_loading {
            self.state = LoadState::Idle;
            self.sync_empty_counts();
        }
        if cleared_refresh || cleared_loading {
            bump_turn();
        }
    }

    /// Drains any finished catalog load without starting a new one.
    pub fn drain_load(&mut self, app: &App) {
        self.take_load(app);
    }

    #[optimize(size)]
    pub fn follow(&mut self, app: &App, can_start: bool, load_bookmarks: bool) {
        self.follow_bookmarks(app, load_bookmarks);
        self.take_load(app);
        if !can_start || !self.is_retro() || app.state.is_closing() {
            return;
        }
        let (needs_load, force_network) = match &self.state {
            LoadState::Idle => (true, false),
            LoadState::Loading(plat)
            | LoadState::NotDownloaded(plat)
            | LoadState::Offline(plat)
            | LoadState::Failed(plat) => (*plat != self.platform, false),
            LoadState::Ready(bundle) if bundle.view.platform() != self.platform => (true, false),
            LoadState::Ready(_) => (self.refresh_turn != platforms::catalog_refresh_turn(), true),
        };
        if needs_load && self.lane.is_free() {
            self.start_load(app, force_network);
        }
    }

    #[optimize(size)]
    pub fn start_load(&mut self, app: &App, force_network: bool) {
        if !self.is_retro() || !self.lane.is_free() || app.state.is_closing() {
            return;
        }
        let platform = self.platform;
        self.stop.store(true, Ordering::Release);
        self.stop = Arc::new(AtomicBool::new(false));
        self.load_gen = self.load_gen.wrapping_add(1);
        let token = self.load_gen;
        let turn = platforms::catalog_refresh_turn();
        let (stop, sd, plat, state, sync) =
            (self.stop.clone(), app.sd.clone(), app.plat.clone(), app.state.clone(), platforms::store_sync());
        let was_idle = matches!(self.state, LoadState::Idle);
        let has_ready = matches!(self.state, LoadState::Ready(ref bundle) if bundle.view.platform() == platform);
        let prev_refresh = self.refresh;
        if has_ready {
            self.refresh = Some(StoreCheck::Checking);
        } else {
            self.state = LoadState::Loading(platform);
            self.refresh = None;
            self.sync_empty_counts();
        }
        let job = move || {
            let stop_check = stop_on(&stop, Some(state.as_ref()));
            let web = WebFetcher::from_system(plat.as_ref());
            let loaded = load_platform_catalog(&sync, sd.as_ref(), Some(&web), platform, force_network, &stop_check);
            (token, platform, loaded)
        };
        if self.lane.start(app, job) {
            self.refresh_turn = turn;
            bump_turn();
        } else if has_ready {
            self.refresh = prev_refresh;
        } else {
            self.state = LoadState::Idle;
            self.sync_empty_counts();
            if !was_idle {
                bump_turn();
            }
        }
    }

    #[optimize(size)]
    fn take_load(&mut self, app: &App) {
        let Some((token, platform, loaded)) = self.lane.take() else { return };
        bump_turn();
        if token != self.load_gen || platform != self.platform {
            return;
        }
        let has_ready = matches!(self.state, LoadState::Ready(ref bundle) if bundle.view.platform() == platform);
        match loaded {
            PlatformLoad::Ready(bundle) => {
                self.shelves = bundle.view.available_shelves();
                self.state = LoadState::Ready(Box::new(bundle));
                self.refresh = None;
                self.rebuild();
            }
            PlatformLoad::NotDownloaded => {
                self.refresh = None;
                if !has_ready {
                    self.shelves.clear();
                    self.state = LoadState::NotDownloaded(platform);
                    self.sync_empty_counts();
                }
            }
            PlatformLoad::Offline => {
                if has_ready {
                    self.refresh = Some(StoreCheck::Offline);
                } else {
                    self.shelves.clear();
                    self.state = LoadState::Offline(platform);
                    self.sync_empty_counts();
                }
            }
            PlatformLoad::Failed(fault) => {
                app.state.log(Note::games_check_failed(fault));
                if has_ready {
                    self.refresh = Some(StoreCheck::Failed);
                } else {
                    self.shelves.clear();
                    self.state = LoadState::Failed(platform);
                    self.sync_empty_counts();
                }
            }
            PlatformLoad::Cancelled => {
                self.refresh = None;
                if !has_ready {
                    self.state = LoadState::Idle;
                    self.sync_empty_counts();
                }
            }
        }
    }

    pub fn follow_bookmarks(&mut self, app: &App, load_bookmarks: bool) {
        if self.bm.follow(app, load_bookmarks) {
            self.rebuild();
        }
    }

    pub fn keep_bookmarks(&mut self, app: &App) {
        self.bm.keep(app);
    }

    pub fn mark_bookmark(&mut self, app: &App, game_key: &str) {
        if self.bm.mark(app, self.platform, game_key) {
            self.rebuild();
            self.follow_bookmarks(app, true);
        }
    }

    pub fn is_bookmarked(&self, game_key: &str) -> bool {
        self.bm.is_bookmarked(self.platform, game_key)
    }

    pub fn is_later_full(&self) -> bool {
        self.bm.is_full()
    }

    pub fn has_table(&self) -> bool {
        matches!(self.state, LoadState::Ready(ref bundle) if bundle.view.platform() == self.platform)
    }

    pub fn is_busy(&self) -> bool {
        matches!(self.state, LoadState::Loading(_))
            || self.refresh == Some(StoreCheck::Checking)
            || !self.lane.is_free()
    }

    pub fn check(&self) -> StoreCheck {
        if let Some(refresh) = self.refresh {
            return refresh;
        }
        match self.state {
            LoadState::Idle => StoreCheck::Reading,
            LoadState::Loading(_) => StoreCheck::Checking,
            LoadState::Ready(_) => StoreCheck::Current,
            LoadState::NotDownloaded(_) => StoreCheck::NotDownloaded,
            LoadState::Offline(_) => StoreCheck::Offline,
            LoadState::Failed(_) => StoreCheck::Failed,
        }
    }

    pub fn can_download(&self) -> bool {
        matches!(self.state, LoadState::NotDownloaded(_))
    }

    pub fn can_retry(&self) -> bool {
        matches!(self.state, LoadState::Offline(_) | LoadState::Failed(_))
    }

    fn sync_empty_counts(&mut self) {
        self.results.clear();
        self.later_count = self.bm.set().count_for_store_platform(self.platform);
        self.shelf_counts = if matches!(self.state, LoadState::Idle | LoadState::Loading(_)) {
            Vec::new()
        } else {
            vec![0, self.later_count]
        };
    }

    #[optimize(size)]
    pub fn rebuild(&mut self) {
        let LoadState::Ready(bundle) = &self.state else {
            self.sync_empty_counts();
            return;
        };
        let platform = self.platform;
        let bookmarks = self.bm.set();
        let is_later = |key: &str| BookmarkKey::for_platform(platform, key).is_some_and(|bm| bookmarks.contains(&bm));
        self.later_count = bundle.view.table().iter().filter(|entry| is_later(entry.key())).count();
        if let RetroShelf::Catalog(id) = &self.shelf
            && !self.shelves.iter().any(|shelf| &shelf.id == id)
        {
            self.shelf = RetroShelf::default();
        }
        let search = self.chosen.search.text();
        self.shelf_counts = if search.is_empty() && !self.shelves.is_empty() {
            self.shelves.iter().map(|shelf| shelf.count).chain([self.later_count]).collect()
        } else {
            bundle.view.count_shelves(&self.shelves, search, false, bookmarks)
        };
        let shelf = match &self.shelf {
            RetroShelf::Catalog(id) => id.as_kind(),
            RetroShelf::PlayLater => ShelfKind::All,
        };
        let query = Query { search, sort: self.sort, shelf, include_hacks: false, region: None };
        let mut indices = bundle.view.query(&query);
        if self.shelf == RetroShelf::PlayLater {
            indices.retain(|&idx| bundle.view.entry_ref(idx).is_some_and(|entry| is_later(entry.key())));
        }
        self.results = indices;
        if let Some(ref key) = self.selected_key
            && let Some(pos) = self.place_of(key)
        {
            self.chosen.cursor.follow(pos, self.results.len(), STORE_LIST_ROWS);
        } else {
            self.chosen.cursor.fit(self.results.len(), STORE_LIST_ROWS);
        }
        self.select();
    }

    pub fn total(&self) -> usize {
        self.results.len()
    }

    pub fn select(&mut self) {
        self.chosen.cursor.fit(self.results.len(), STORE_LIST_ROWS);
        self.selected_key = self.entry_at(self.chosen.cursor.cursor()).map(|entry| entry.key().to_string());
    }

    pub fn go_to_top(&mut self) {
        self.chosen.cursor = RowCursor::default();
        self.rebuild();
    }

    pub fn go_back(&mut self, before: Before) {
        self.chosen.cursor = before.cursor;
        self.selected_key = before.selected;
        self.rebuild();
    }

    pub fn place_of(&self, key: &str) -> Option<usize> {
        let LoadState::Ready(bundle) = &self.state else { return None };
        self.results.iter().position(|&idx| bundle.view.entry_ref(idx).is_some_and(|entry| entry.key() == key))
    }

    pub fn entry_at(&self, at: usize) -> Option<CatalogEntryRef<'_>> {
        let LoadState::Ready(bundle) = &self.state else { return None };
        bundle.view.entry_ref(*self.results.get(at)?)
    }

    pub fn find(&self, key: &str) -> Option<CatalogEntryRef<'_>> {
        self.entry_at(self.place_of(key)?)
    }

    pub fn collections(&self) -> &[Collection] {
        match &self.state {
            LoadState::Ready(bundle) => &bundle.collections,
            _ => &[],
        }
    }

    pub fn shelf_names(&self) -> Vec<String> {
        retro_card::shelf_names(&self.shelves)
    }

    pub fn shelf_counts(&self) -> Vec<usize> {
        self.shelf_counts.clone()
    }

    pub fn shelf_at(&self) -> usize {
        if self.shelves.is_empty() {
            return usize::from(self.shelf == RetroShelf::PlayLater);
        }
        match &self.shelf {
            RetroShelf::Catalog(id) => self.shelves.iter().position(|shelf| &shelf.id == id).unwrap_or(0),
            RetroShelf::PlayLater => self.shelves.len(),
        }
    }

    pub fn active_shelf_name(&self) -> String {
        let names = self.shelf_names();
        names.get(self.shelf_at()).cloned().unwrap_or_else(|| language::string(ui::Label::ChipAll))
    }

    #[optimize(size)]
    pub fn select_shelf_at(&mut self, at: usize) {
        self.shelf = if self.shelves.is_empty() {
            if at == 1 { RetroShelf::PlayLater } else { RetroShelf::default() }
        } else {
            self.shelves.get(at).map_or(RetroShelf::PlayLater, |shelf| RetroShelf::Catalog(shelf.id.clone()))
        };
        self.rebuild();
    }

    #[optimize(size)]
    pub fn step_shelf(&mut self, delta: i32) {
        let len = self.shelf_names().len();
        if len > 1 && delta != 0 {
            let next = (self.shelf_at() as isize + delta as isize).rem_euclid(len as isize) as usize;
            self.select_shelf_at(next);
        }
    }

    pub fn is_narrowed(&self) -> bool {
        !matches!(self.shelf, RetroShelf::Catalog(ShelfId::All) | RetroShelf::PlayLater)
    }

    pub fn row(&self, at: usize) -> Option<StoreRow> {
        self.entry_at(at).map(|entry| retro_card::row(entry, self.sort, self.is_bookmarked(entry.key())))
    }

    #[optimize(size)]
    pub fn detail(&self, at: usize, is_old_3ds: bool) -> Option<GameDetail> {
        let LoadState::Ready(bundle) = &self.state else { return None };
        let entry = self.entry_at(at)?;
        let active = match &self.shelf {
            RetroShelf::Catalog(ShelfId::Collection(id)) => Some(id.as_str()),
            _ => None,
        };
        let marked = self.is_bookmarked(entry.key());
        Some(retro_card::detail(entry, self.platform, &bundle.view, active, marked, is_old_3ds))
    }

    #[optimize(size)]
    pub fn detail_for(&self, key: &str, is_old_3ds: bool) -> Option<GameDetail> {
        self.detail(self.place_of(key)?, is_old_3ds)
    }

    pub fn groups_for(&self, key: &str, is_old_3ds: bool, about: Option<Vec<String>>) -> Option<Vec<FactGroup>> {
        let entry = self.find(key)?;
        let marked = self.is_bookmarked(entry.key());
        Some(retro_card::groups(entry, self.platform, self.collections(), marked, is_old_3ds, about))
    }
}
