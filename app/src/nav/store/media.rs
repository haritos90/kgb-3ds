//! On-demand Details descriptions and dual-screen Store game screenshots.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use server::catalog::Listed;
use server::lock::LockExt;
use server::store::catalog::sync::WebFetcher;
use server::store::catalog::sync::loader::{DescOutcome, ShotsOutcome, load_description, load_game_shots, stop_on};
use server::store::catalog::{RetroMedia, ShotSources, StorePlatform, ThumbKinds, resolve_shots};
use server::store::details::Shot;
use server::store::extras::shard::ShardCache;
use server::title_id;
use ui::Label;
use ui::model::StoreSection;

use super::options::Target;
use super::{Page, State, platforms};
use crate::app::App;
use crate::language;
use crate::nav::lane::Lane;

/// Coordinates for an on-demand description lookup.
#[derive(Clone, PartialEq, Eq)]
pub struct DescRequest {
    pub platform: StorePlatform,
    pub key: String,
    pub product: Option<String>,
}

/// Coordinates for an on-demand game screenshot lookup.
#[derive(Clone, PartialEq, Eq)]
pub struct ShotsRequest {
    pub platform: StorePlatform,
    pub key: String,
    pub name: Option<String>,
    pub code4: Option<String>,
    pub source_table: Option<String>,
    pub box_url: Option<String>,
    pub snap_url: Option<String>,
    pub thumb_kinds: ThumbKinds,
}

impl ShotsRequest {
    fn retro_media(&self) -> RetroMedia<'_> {
        RetroMedia {
            box_url: self.box_url.as_deref(),
            snap_url: self.snap_url.as_deref(),
            name: self.name.as_deref(),
            code4: self.code4.as_deref(),
            source_table: self.source_table.as_deref(),
            thumb_kinds: self.thumb_kinds,
        }
    }
}

/// Off-thread loader for Store game descriptions and screenshots.
#[derive(Default)]
pub struct GameMedia {
    /// Locked off-thread so `NoThread` keeps cached shards.
    shards: Arc<Mutex<Option<ShardCache>>>,
    desc: Option<(DescRequest, Option<DescOutcome>)>,
    desc_lane: Lane<(DescRequest, DescOutcome)>,
    desc_stop: Arc<AtomicBool>,
    shots: Option<(ShotsRequest, Option<ShotsOutcome>)>,
    shots_lane: Lane<(ShotsRequest, ShotsOutcome)>,
    shots_stop: Arc<AtomicBool>,
}

/// Extracts a 4-character game code from a serial string.
#[optimize(size)]
fn extract_code4(raw: &str) -> Option<String> {
    raw.rsplit('-')
        .find(|seg| seg.len() == 4 && seg.bytes().all(|byte| byte.is_ascii_alphanumeric()))
        .map(str::to_ascii_uppercase)
}

/// Extracts a 4-character game code from retro code or product.
#[optimize(size)]
fn retro_code4(code: Option<&str>, product: Option<&str>) -> Option<String> {
    code.and_then(extract_code4).or_else(|| product.and_then(extract_code4))
}

/// Extracts a 4-character game code from product or Title ID.
#[optimize(size)]
fn code4_of(id: u64, product: Option<&str>) -> Option<String> {
    if let Some(code) = product.and_then(extract_code4) {
        return Some(code);
    }
    let high = id >> 32;
    if high == 0x0004_8004 || high == 0x0004_8005 {
        let bytes = (id as u32).to_be_bytes();
        if bytes.iter().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit()) {
            return std::str::from_utf8(&bytes).ok().map(str::to_string);
        }
    }
    None
}

impl GameMedia {
    /// Cancels description and screenshot fetches on leaving Store.
    pub(super) fn cancel(&mut self) {
        self.desc_stop.store(true, Ordering::Release);
        self.shots_stop.store(true, Ordering::Release);
        self.desc = None;
        self.shots = None;
    }

    #[optimize(size)]
    fn follow_desc(&mut self, app: &App, active: Option<DescRequest>) {
        if let Some((req, outcome)) = self.desc_lane.take()
            && self.desc.as_ref().is_some_and(|(cur, _)| *cur == req)
        {
            self.desc = Some((req, Some(outcome)));
        }
        let Some(req) = active else {
            self.desc_stop.store(true, Ordering::Release);
            self.desc = None;
            return;
        };
        if self.desc.as_ref().is_some_and(|(cur, _)| *cur == req) {
            return;
        }
        if !self.desc_lane.is_free() || app.state.is_closing() {
            self.desc_stop.store(true, Ordering::Release);
            return;
        }
        self.desc_stop = Arc::new(AtomicBool::new(false));
        let stop = self.desc_stop.clone();
        let sd = app.sd.clone();
        let plat = app.plat.clone();
        let state = app.state.clone();
        let sync = platforms::store_sync();
        let shards = self.shards.clone();
        let job_req = req.clone();
        let job = move || {
            let stop_check = stop_on(&stop, Some(state.as_ref()));
            let web = WebFetcher::from_system(plat.as_ref());
            let mut cache = shards.locked().take().unwrap_or_default();
            let outcome = load_description(
                &sync,
                sd.as_ref(),
                &web,
                &mut cache,
                job_req.platform,
                &job_req.key,
                job_req.product.as_deref(),
                &stop_check,
            );
            *shards.locked() = Some(cache);
            (job_req, outcome)
        };
        if self.desc_lane.start(app, job) {
            self.desc = Some((req, None));
        }
    }

    #[optimize(size)]
    pub(super) fn follow_shots(&mut self, app: &App, active: Option<ShotsRequest>) {
        if let Some((req, outcome)) = self.shots_lane.take()
            && self.shots.as_ref().is_some_and(|(cur, _)| *cur == req)
        {
            self.shots = Some((req, Some(outcome)));
        }
        let Some(req) = active else {
            self.shots_stop.store(true, Ordering::Release);
            self.shots = None;
            return;
        };
        if self.shots.as_ref().is_some_and(|(cur, _)| *cur == req) {
            return;
        }
        self.shots = None;
        if app.state.is_closing() {
            self.shots_stop.store(true, Ordering::Release);
            return;
        }
        if !matches!(req.platform, StorePlatform::ThreeDs | StorePlatform::DsAndDsi) {
            self.shots_stop.store(true, Ordering::Release);
            let sources = ShotSources { retro: req.retro_media(), ..ShotSources::default() };
            let list = resolve_shots(req.platform, &req.key, &sources)
                .into_iter()
                .map(server::store::catalog::ResolvedShot::into_shot)
                .collect();
            self.shots = Some((req, Some(ShotsOutcome::Ready(list))));
            return;
        }
        if !self.shots_lane.is_free() {
            self.shots_stop.store(true, Ordering::Release);
            return;
        }
        self.shots_stop = Arc::new(AtomicBool::new(false));
        let (stop, sd, plat, state, sync) =
            (self.shots_stop.clone(), app.sd.clone(), app.plat.clone(), app.state.clone(), platforms::store_sync());
        let job_req = req.clone();
        let job = move || {
            let stop_check = stop_on(&stop, Some(state.as_ref()));
            let web = WebFetcher::from_system(plat.as_ref());
            let outcome = load_game_shots(
                &sync,
                sd.as_ref(),
                &web,
                job_req.platform,
                &job_req.key,
                job_req.code4.as_deref(),
                None,
                job_req.retro_media(),
                &stop_check,
            );
            (job_req, outcome)
        };
        if self.shots_lane.start(app, job) {
            self.shots = Some((req, None));
        }
    }

    #[optimize(size)]
    pub fn about_lines(&self, req: &DescRequest) -> Vec<String> {
        let Some((cur, outcome)) = &self.desc else { return vec![language::PENDING.to_string()] };
        if cur != req {
            return vec![language::PENDING.to_string()];
        }
        match outcome {
            None => vec![language::PENDING.to_string()],
            Some(DescOutcome::Found(entry)) => match &entry.description {
                Some(desc) if !desc.text.trim().is_empty() => {
                    desc.text.lines().map(str::trim).filter(|line| !line.is_empty()).map(str::to_string).collect()
                }
                _ => vec![language::string(Label::EmptyNoDescription)],
            },
            Some(DescOutcome::Offline) => vec![language::string(Label::EmptyDescOffline)],
            Some(DescOutcome::Missing | DescOutcome::Failed) => vec![language::string(Label::EmptyNoDescription)],
        }
    }

    pub fn shots(&self) -> &[Shot] {
        match &self.shots {
            Some((_, Some(ShotsOutcome::Ready(list)))) => list,
            _ => &[],
        }
    }

    pub fn shots_outcome(&self) -> Option<&ShotsOutcome> {
        self.shots.as_ref().and_then(|(_, outcome)| outcome.as_ref())
    }

    #[cfg(test)]
    pub(super) fn is_desc_stopped(&self) -> bool {
        self.desc_stop.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn is_shots_stopped(&self) -> bool {
        self.shots_stop.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(super) fn set_shots_outcome(&mut self, req: ShotsRequest, outcome: Option<ShotsOutcome>) {
        self.shots = Some((req, outcome));
    }
}

impl State {
    /// Whether pressing X can open screenshots on the selected row.
    pub(super) fn has_shots_target(&self) -> bool {
        self.has_app() || (self.section == StoreSection::Games && self.has_item())
    }

    /// Resolved screenshots for the open Shots page.
    pub(super) fn active_shots(&self) -> &[Shot] {
        match self.section {
            StoreSection::Homebrew => self.extras.shots(),
            StoreSection::Games => self.media.shots(),
        }
    }

    #[optimize(size)]
    fn active_desc_request(&self) -> Option<DescRequest> {
        if self.section != StoreSection::Games || !matches!(self.page, Page::Details { .. }) {
            return None;
        }
        match &self.opened {
            Some(Target::Game(id)) => {
                let line = self.acted_game()?;
                let game = line.row.game();
                let is_dsi = self.retro.platform() == StorePlatform::DsAndDsi
                    || game.is_some_and(|row| row.kind == Listed::DsiWare);
                let platform = if is_dsi { StorePlatform::DsAndDsi } else { StorePlatform::ThreeDs };
                let product = game.map(|row| row.product.clone()).filter(|prod| !prod.is_empty());
                Some(DescRequest { platform, key: title_id::hex(*id).to_string(), product })
            }
            Some(Target::Retro(platform, key)) => {
                let entry = self.retro.find(key)?;
                let product = entry.product().map(str::to_string);
                let desc_key = (*platform == StorePlatform::DsAndDsi)
                    .then(|| retro_code4(entry.code(), product.as_deref()))
                    .flatten()
                    .unwrap_or_else(|| key.clone());
                Some(DescRequest { platform: *platform, key: desc_key, product })
            }
            _ => None,
        }
    }

    #[optimize(size)]
    fn active_shots_request(&self) -> Option<ShotsRequest> {
        if self.section != StoreSection::Games || !matches!(self.page, Page::Shots { .. }) {
            return None;
        }
        match &self.opened {
            Some(Target::Game(id)) => {
                let line = self.acted_game()?;
                let game = line.row.game();
                let is_dsi = self.retro.platform() == StorePlatform::DsAndDsi
                    || game.is_some_and(|row| row.kind == Listed::DsiWare);
                let platform = if is_dsi { StorePlatform::DsAndDsi } else { StorePlatform::ThreeDs };
                let product = game.map(|row| row.product.as_str()).filter(|prod| !prod.is_empty());
                let code4 = is_dsi.then(|| code4_of(*id, product)).flatten();
                Some(ShotsRequest {
                    platform,
                    key: title_id::hex(*id).to_string(),
                    name: None,
                    code4,
                    source_table: None,
                    box_url: None,
                    snap_url: None,
                    thumb_kinds: ThumbKinds::EMPTY,
                })
            }
            Some(Target::Retro(platform, key)) => {
                let entry = self.retro.find(key)?;
                let row = entry.row();
                let code4 = retro_code4(entry.code(), entry.product());
                let name = (!entry.name().is_empty()).then(|| entry.name().to_string());
                let source_table = (!entry.source_table().is_empty()).then(|| entry.source_table().to_string());
                Some(ShotsRequest {
                    platform: *platform,
                    key: key.clone(),
                    name,
                    code4,
                    source_table,
                    box_url: row.box_url().map(str::to_string),
                    snap_url: row.snap_url().map(str::to_string),
                    thumb_kinds: entry.thumb_kinds(),
                })
            }
            _ => None,
        }
    }

    /// Runs on-demand description and game screenshot loaders while open.
    pub(super) fn follow_game_media(&mut self, app: &App) {
        let desc_req = self.active_desc_request();
        self.media.follow_desc(app, desc_req);
        let shots_req = self.active_shots_request();
        self.media.follow_shots(app, shots_req);
    }

    /// On-demand `About` lines for the open Store game Details page.
    pub(super) fn game_about_lines(&self) -> Option<Vec<String>> {
        let req = self.active_desc_request()?;
        Some(self.media.about_lines(&req))
    }

    /// Message shown when a Store game has no screenshot ready.
    #[optimize(size)]
    pub(super) fn why_no_game_shot(&self) -> String {
        let label = match self.media.shots_outcome() {
            None => Label::EmptyLoading,
            Some(ShotsOutcome::Ready(list)) if !list.is_empty() => Label::EmptyLoading,
            Some(ShotsOutcome::Offline) => Label::EmptyStoreOffline,
            Some(ShotsOutcome::Ready(_) | ShotsOutcome::Failed) => Label::EmptyGameNoShots,
        };
        language::string(label)
    }
}
