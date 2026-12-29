//! Retro Store catalog state, background loader, shelves, and cross-platform bookmarks.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use server::store::catalog::bookmarks;
use server::store::catalog::sync::WebFetcher;
use server::store::catalog::sync::loader::{PlatformBundle, PlatformLoad, load_platform_catalog, stop_on};
use server::store::catalog::{
    BookmarkKey, Bookmarks, CatalogEntryRef, MAX_BOOKMARKS, Query, ShelfId, ShelfKind, ShelfSummary, StorePlatform,
    StoreSort,
};
use server::store::extras::collections::Collection;
use ui::model::{FactGroup, GameDetail, StoreCheck, StoreRow};
use ui::screens::STORE_LIST_ROWS;

use super::search::Before;
use super::{Chosen, platforms, reading, retro_card};
use crate::app::App;
use crate::language;
use crate::nav::RowCursor;
use crate::nav::lane::Lane;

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
    lane: Lane<(StorePlatform, PlatformLoad)>,
    stop: Arc<AtomicBool>,
    results: Vec<usize>,
    shelves: Vec<ShelfSummary>,
    later_count: usize,
    selected_key: Option<String>,
    bookmarks: Bookmarks,
    bookmarks_loaded: bool,
    bookmarks_turn: u32,
    bm_lane: Lane<Option<Bookmarks>>,
    bm_queue: VecDeque<(BookmarkKey, bool)>,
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
            lane: Lane::default(),
            stop: Arc::default(),
            results: Vec::new(),
            shelves: Vec::new(),
            later_count: 0,
            selected_key: None,
            bookmarks: Bookmarks::default(),
            bookmarks_loaded: false,
            bookmarks_turn: 0,
            bm_lane: Lane::default(),
            bm_queue: VecDeque::new(),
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

    #[optimize(size)]
    pub fn set_platform(&mut self, platform: StorePlatform) {
        if self.platform == platform {
            return;
        }
        self.stop.store(true, Ordering::Release);
        self.platform = platform;
        self.shelf = RetroShelf::default();
        self.chosen.search.clear();
        self.chosen.cursor = RowCursor::default();
        self.selected_key = None;
        self.refresh = None;
        self.results.clear();
        self.shelves.clear();
        self.later_count = 0;
        self.state = LoadState::Idle;
    }

    #[optimize(size)]
    pub fn follow(&mut self, app: &App) {
        self.follow_bookmarks(app);
        if !self.is_retro() {
            return;
        }
        self.take_load();
        let needs_load = match &self.state {
            LoadState::Idle => true,
            LoadState::Loading(plat)
            | LoadState::NotDownloaded(plat)
            | LoadState::Offline(plat)
            | LoadState::Failed(plat) => *plat != self.platform,
            LoadState::Ready(bundle) => bundle.view.platform() != self.platform,
        };
        if needs_load && self.lane.is_free() {
            self.start_load(app, false);
        }
    }

    #[optimize(size)]
    pub fn start_load(&mut self, app: &App, force_network: bool) {
        if !self.is_retro() || !self.lane.is_free() {
            return;
        }
        let platform = self.platform;
        self.stop.store(true, Ordering::Release);
        self.stop = Arc::new(AtomicBool::new(false));
        let (stop, sd, plat, sync) = (self.stop.clone(), app.sd.clone(), app.plat.clone(), platforms::store_sync());
        let has_ready = matches!(self.state, LoadState::Ready(ref bundle) if bundle.view.platform() == platform);
        let prev_refresh = self.refresh;
        if has_ready {
            self.refresh = Some(StoreCheck::Checking);
        } else {
            self.state = LoadState::Loading(platform);
            self.refresh = None;
        }
        let job = move || {
            let stop_check = stop_on(&stop);
            let loaded = if force_network {
                let web = WebFetcher::from_system(plat.as_ref());
                load_platform_catalog(&sync, sd.as_ref(), Some(&web), platform, true, &stop_check)
            } else {
                load_platform_catalog(&sync, sd.as_ref(), None, platform, false, &stop_check)
            };
            (platform, loaded)
        };
        if !self.lane.start(app, job) {
            if has_ready {
                self.refresh = prev_refresh;
            } else {
                self.state = LoadState::Idle;
            }
        }
    }

    #[optimize(size)]
    fn take_load(&mut self) {
        let Some((platform, loaded)) = self.lane.take() else { return };
        if platform != self.platform {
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
                    self.state = LoadState::NotDownloaded(platform);
                }
            }
            PlatformLoad::Offline => {
                if has_ready {
                    self.refresh = Some(StoreCheck::Offline);
                } else {
                    self.state = LoadState::Offline(platform);
                }
            }
            PlatformLoad::Failed => {
                if has_ready {
                    self.refresh = Some(StoreCheck::Failed);
                } else {
                    self.state = LoadState::Failed(platform);
                }
            }
            PlatformLoad::Cancelled => {
                self.refresh = None;
                if !has_ready {
                    self.state = LoadState::Idle;
                }
            }
        }
    }

    #[optimize(size)]
    pub fn follow_bookmarks(&mut self, app: &App) {
        if let Some(result) = self.bm_lane.take() {
            if let Some(updated) = result {
                self.bookmarks = updated;
                for (key, wanted) in &self.bm_queue {
                    if *wanted {
                        if self.bookmarks.add(key.clone()).is_err() {
                            break;
                        }
                    } else {
                        self.bookmarks.remove(key);
                    }
                }
            }
            self.bookmarks_loaded = true;
            self.bookmarks_turn = bookmarks::turn();
            self.rebuild();
        }
        if !self.bm_lane.is_free() {
            return;
        }
        if let Some((key, wanted)) = self.bm_queue.pop_front() {
            let (sd, retry) = (app.sd.clone(), key.clone());
            if !self.bm_lane.start(app, move || reading::toggle_bookmark(sd.as_ref(), key, wanted)) {
                self.bm_queue.push_front((retry, wanted));
            }
            return;
        }
        if self.is_retro() && (!self.bookmarks_loaded || self.bookmarks_turn != bookmarks::turn()) {
            let sd = app.sd.clone();
            if self.bm_lane.start(app, move || reading::load_bookmarks(sd.as_ref())) {
                self.bookmarks_turn = bookmarks::turn();
            }
        }
    }

    #[optimize(size)]
    pub fn keep_bookmarks(&mut self, app: &App) {
        if let Some(Some(updated)) = self.bm_lane.take() {
            self.bookmarks = updated;
        }
        reading::flush_bookmarks(app, std::mem::take(&mut self.bm_queue));
    }

    #[optimize(size)]
    pub fn mark_bookmark(&mut self, app: &App, game_key: &str) {
        let Some(key) = BookmarkKey::for_platform(self.platform, game_key) else { return };
        let wanted = !self.bookmarks.contains(&key);
        if wanted && self.bookmarks.add(key.clone()).is_err() {
            return;
        }
        if !wanted {
            self.bookmarks.remove(&key);
        }
        self.bm_queue.push_back((key, wanted));
        self.rebuild();
        self.follow_bookmarks(app);
    }

    pub fn is_bookmarked(&self, game_key: &str) -> bool {
        BookmarkKey::for_platform(self.platform, game_key).is_some_and(|key| self.bookmarks.contains(&key))
    }

    pub fn is_later_full(&self) -> bool {
        self.bookmarks.len() >= MAX_BOOKMARKS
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
            LoadState::Idle | LoadState::Loading(_) => StoreCheck::Reading,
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

    #[optimize(size)]
    pub fn rebuild(&mut self) {
        let LoadState::Ready(bundle) = &self.state else {
            self.results.clear();
            self.later_count = 0;
            return;
        };
        let platform = self.platform;
        self.later_count = bundle
            .view
            .table()
            .iter()
            .filter(|entry| {
                BookmarkKey::for_platform(platform, entry.key()).is_some_and(|key| self.bookmarks.contains(&key))
            })
            .count();
        if let RetroShelf::Catalog(id) = &self.shelf
            && !self.shelves.iter().any(|shelf| &shelf.id == id)
        {
            self.shelf = RetroShelf::default();
        }
        let shelf = match &self.shelf {
            RetroShelf::Catalog(id) => id.as_kind(),
            RetroShelf::PlayLater => ShelfKind::All,
        };
        let query =
            Query { search: self.chosen.search.text(), sort: self.sort, shelf, include_hacks: false, region: None };
        let mut indices = bundle.view.query(&query);
        if self.shelf == RetroShelf::PlayLater {
            indices.retain(|&idx| {
                bundle
                    .view
                    .entry_ref(idx)
                    .and_then(|entry| BookmarkKey::for_platform(platform, entry.key()))
                    .is_some_and(|key| self.bookmarks.contains(&key))
            });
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
        let LoadState::Ready(bundle) = &self.state else {
            return if matches!(self.state, LoadState::Idle | LoadState::Loading(_)) {
                Vec::new()
            } else {
                vec![0, self.later_count]
            };
        };
        let search = self.chosen.search.text();
        retro_card::shelf_counts(&bundle.view, &self.shelves, search, self.sort, &self.bookmarks, self.later_count)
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
        !matches!(self.shelf, RetroShelf::Catalog(ShelfId::All))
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
