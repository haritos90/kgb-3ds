//! HOME Menu and DSiWare slot gauges, summary, and detail page.

mod offload;
#[cfg(test)]
mod tests;

use server::emu::limits::{self, Count, DSIWARE_LIMIT, DSIWARE_NEAR, HOME_MENU_LIMIT, HOME_MENU_NEAR, Level};
use server::platform::Media;
use ui::Label;
use ui::model::{Bottom, Fact, Gauge, Key, List, Menu, MenuRow, Opens, Place, Readings, Tone, Top};
use ui::pace::Stamp;
use ui::screens::MENU_WINDOW;

use self::offload::{CandidateRow, Offload, collect_candidates};
use crate::app::App;
use crate::language;
use crate::nav::{Control, Frame, Keys};

/// Heading row above the offload candidates list.
const OFFLOAD_HEADINGS: [usize; 1] = [0];

/// Cached non-blocking snapshot of HOME Menu and DSiWare limits.
pub(super) struct Limits {
    budget_stamp: Option<u32>,
    candidates_stamp: Option<u32>,
    home: Option<Count>,
    dsiware: Option<Count>,
    candidates: Vec<CandidateRow>,
    place: Place,
    reloading: bool,
    offload: Offload,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            budget_stamp: None,
            candidates_stamp: None,
            home: None,
            dsiware: None,
            candidates: Vec::new(),
            place: Place::headed(&OFFLOAD_HEADINGS),
            reloading: false,
            offload: Offload::default(),
        }
    }
}

fn percent(now: usize, limit: usize) -> u8 {
    if limit == 0 {
        return 0;
    }
    ((now.min(limit) * 100 + limit / 2) / limit).min(100) as u8
}

fn level_tone(level: Level, normal: Tone) -> Tone {
    match level {
        Level::Normal => normal,
        Level::Near => Tone::Warn,
        Level::Full | Level::Over => Tone::Bad,
    }
}

fn num(value: usize) -> String {
    language::count(value as u64)
}

#[optimize(size)]
fn slot_gauge(label: Label, count: Option<Count>) -> Gauge {
    let Some(count) = count else {
        return Gauge::new(language::text(label), language::UNKNOWN).with_tone(Tone::Muted);
    };
    let value = language::fill(Label::ValueItemsOf, &[&num(count.now), &num(count.limit)]);
    Gauge::new(language::text(label), value)
        .with_level(percent(count.now, count.limit))
        .with_tone(level_tone(count.now_level(), Tone::Plain))
}

fn ratio(count: Count) -> String {
    language::fill(Label::LimitsRatio, &[&num(count.now), &num(count.limit)])
}

fn plain_of(now: usize, limit: usize) -> String {
    language::fill(Label::LimitsOfPlain, &[&num(now), &num(limit)])
}

fn fact(label: Label, value: String, tone: Tone) -> Fact {
    Fact { label: language::string(label), value, tone, mark: None }
}

#[optimize(size)]
fn count_fact(label: Label, count: Option<Count>) -> Fact {
    let Some(count) = count else {
        return fact(label, language::string(Label::LimitsNotRead), Tone::Muted);
    };
    let state = match count.now_level() {
        Level::Normal => None,
        Level::Near => Some(Label::LimitsStateNear),
        Level::Full => Some(Label::LimitsStateFull),
        Level::Over => Some(Label::LimitsStateOver),
    };
    let value = match state {
        Some(state) => {
            language::fill(Label::LimitsOfStatus, &[&num(count.now), &num(count.limit), language::text(state)])
        }
        None => plain_of(count.now, count.limit),
    };
    fact(label, value, level_tone(count.now_level(), Tone::Plain))
}

fn free_fact(label: Label, count: Option<Count>) -> Fact {
    let Some(count) = count else {
        return fact(label, language::UNKNOWN.into(), Tone::Muted);
    };
    let tone = if count.free_now() == 0 { Tone::Bad } else { Tone::Plain };
    fact(label, num(count.free_now()), tone)
}

fn quiet(name: String) -> MenuRow {
    MenuRow {
        name,
        value: String::new(),
        note: String::new(),
        tone: Tone::Muted,
        opens: Opens::Nothing,
        is_enabled: false,
    }
}

fn line(name: String, value: String) -> MenuRow {
    MenuRow { name, value, note: String::new(), tone: Tone::Muted, opens: Opens::Nothing, is_enabled: true }
}

impl Limits {
    /// Opens the detail page scrolled to the top.
    pub fn open(&mut self) {
        self.place = Place::headed(&OFFLOAD_HEADINGS);
        self.offload.close_confirm();
    }

    /// Closes any open confirmation modal when leaving the page.
    pub fn leave(&mut self) {
        self.offload.close_confirm();
    }

    /// Whether a background offload job runs or awaits harvest.
    pub fn is_busy(&self) -> bool {
        self.offload.is_busy()
    }

    /// Whether cached slot counts or candidates lag the listing.
    pub fn is_behind(&self, app: &App, wants_candidates: bool) -> bool {
        if !app.plat.knows_titles() {
            return false;
        }
        let stamp = app.plat.titles_stamp();
        self.budget_stamp != Some(stamp) || (wants_candidates && self.candidates_stamp != Some(stamp))
    }

    /// Adds live offload and modal state to the page stamp.
    pub fn stamp(&self, shown: Stamp) -> Stamp {
        self.offload.stamp(shown).with_flag(self.reloading)
    }

    /// Harvests a finished offload; returns whether titles changed.
    #[optimize(size)]
    pub fn finish_offload(&mut self, app: &App) -> bool {
        let Some((title_id, media)) = self.offload.harvest(app) else { return false };
        self.apply_removed(title_id, media);
        self.reloading = true;
        self.budget_stamp = None;
        self.candidates_stamp = None;
        true
    }

    fn apply_removed(&mut self, title_id: u64, media: Media) {
        self.candidates.retain(|row| row.title_id != title_id || row.media != media);
        if media == Media::Sd
            && limits::is_home_base_id(title_id)
            && let Some(home) = &mut self.home
        {
            home.now = home.now.saturating_sub(1);
            home.after = home.after.saturating_sub(1);
        }
        self.offload.reconcile(&self.candidates);
        self.fit_cursor();
    }

    fn is_heading(&self, row: usize) -> bool {
        !self.candidates.is_empty() && (row == 0 || row == self.candidates.len() + 1)
    }

    fn selected_candidate(&self) -> Option<&CandidateRow> {
        let index = self.place.cursor().checked_sub(1)?;
        self.candidates.get(index)
    }

    fn selected_actionable(&self) -> Option<&CandidateRow> {
        if self.is_busy() || self.reloading {
            return None;
        }
        self.selected_candidate().filter(|row| row.can_offload && row.rom_path.is_some())
    }

    fn reveal_guidance_heading(&mut self, total: usize) {
        let guidance_heading = self.candidates.len() + 1;
        if self.place.cursor() == guidance_heading + 1 {
            let revealed = MENU_WINDOW.reveal(self.place.offset(), guidance_heading, total);
            if revealed != self.place.offset() {
                self.place.scroll(Some(revealed), total, MENU_WINDOW);
                self.place.jump(guidance_heading + 1, total, MENU_WINDOW);
            }
        }
    }

    fn fit_cursor(&mut self) {
        let total = self.row_count();
        if self.candidates.is_empty() {
            let offset = MENU_WINDOW.clamp(self.place.offset(), total);
            self.place = Place::headed(&OFFLOAD_HEADINGS);
            self.place.scroll(Some(offset), total, MENU_WINDOW);
            return;
        }
        let guidance_heading = self.candidates.len() + 1;
        let mut cursor = self.place.cursor().min(total.saturating_sub(1));
        if cursor == 0 {
            cursor = 1;
        } else if cursor == guidance_heading {
            // Keep focus on the last candidate when one disappears.
            cursor = self.candidates.len();
        }
        self.place.jump(cursor, total, MENU_WINDOW);
        self.reveal_guidance_heading(total);
    }

    /// Refreshes cached counts and harvests offloads without blocking.
    #[optimize(size)]
    pub fn prepare(&mut self, app: &App, wants_candidates: bool) {
        self.finish_offload(app);
        if !app.plat.knows_titles() {
            self.offload.close_confirm();
            if self.is_busy() || self.reloading {
                return;
            }
            self.budget_stamp = None;
            self.candidates_stamp = None;
            self.home = None;
            self.dsiware = None;
            self.candidates.clear();
            return;
        }
        let stamp = app.plat.titles_stamp();
        let need_budget = self.budget_stamp != Some(stamp);
        let need_candidates = wants_candidates && self.candidates_stamp != Some(stamp);
        if !need_budget && !need_candidates {
            self.reloading = false;
            return;
        }
        let own_id = app.plat.own_title().map(|(id, _)| id);
        let refreshed = app.plat.with_known_titles_now(|titles, is_whole| {
            let budget = need_budget.then(|| {
                let counted = limits::budget(titles, &[]);
                (counted.home, is_whole.then_some(counted.dsiware))
            });
            let candidates = need_candidates.then(|| collect_candidates(titles, own_id));
            (budget, candidates)
        });
        if let Some((budget, candidates)) = refreshed {
            if let Some((home, dsiware)) = budget {
                self.budget_stamp = Some(stamp);
                self.home = Some(home);
                self.dsiware = dsiware;
                self.reloading = false;
            }
            if let Some(candidates) = candidates {
                self.candidates_stamp = Some(stamp);
                self.candidates = candidates;
                self.reloading = false;
                self.offload.reconcile(&self.candidates);
                self.fit_cursor();
            }
        }
    }

    /// HOME Menu and DSiWare gauges for Storage and power.
    pub fn gauges(&self) -> [Gauge; 2] {
        [slot_gauge(Label::GaugeHomeTitles, self.home), slot_gauge(Label::GaugeDsiware, self.dsiware)]
    }

    /// Tag value and tone for the System menu row.
    #[optimize(size)]
    pub fn menu_row(&self) -> (String, Tone) {
        if self.home.is_none() && self.dsiware.is_none() {
            return (language::UNKNOWN.into(), Tone::Muted);
        }
        let part = |count: Option<Count>| count.map_or_else(|| language::UNKNOWN.into(), ratio);
        let value = language::fill(Label::LimitsSummary, &[&part(self.home), &part(self.dsiware)]);
        (value, level_tone(self.worst_level(), Tone::Muted))
    }

    fn worst_level(&self) -> Level {
        let home = self.home.map_or(Level::Normal, Count::now_level);
        let dsiware = self.dsiware.map_or(Level::Normal, Count::now_level);
        home.max(dsiware)
    }

    #[inline(never)]
    #[optimize(size)]
    fn rows(&self) -> Vec<MenuRow> {
        let mut rows = Vec::new();
        if self.home.is_none() {
            rows.push(quiet(language::string(Label::LimitsUnreadOpen)));
            rows.push(quiet(language::string(Label::LimitsUnreadNoScan)));
        } else {
            let count =
                if self.candidates.is_empty() { String::new() } else { language::count(self.candidates.len() as u64) };
            rows.push(MenuRow::heading(language::string(Label::LimitsGroupOffload), count));
            if self.candidates.is_empty() {
                rows.push(quiet(language::string(Label::LimitsNoneMovable)));
            } else {
                let blocked = self.is_busy() || self.reloading;
                for candidate in &self.candidates {
                    let is_active = self.offload.is_active(candidate.title_id, candidate.media);
                    let is_enabled = candidate.can_offload && !blocked;
                    let value = if is_active {
                        language::string(Label::JobBusy)
                    } else {
                        language::string(candidate.kind.label())
                    };
                    let tone = if is_enabled { Tone::Good } else { Tone::Muted };
                    rows.push(MenuRow {
                        name: candidate.name.clone(),
                        value,
                        note: String::new(),
                        tone,
                        opens: Opens::Nothing,
                        is_enabled,
                    });
                }
            }
        }
        rows.push(MenuRow::heading(language::string(Label::LimitsGroupGuidance), String::new()));
        for label in [Label::LimitsGuideRoms, Label::LimitsGuideKeep, Label::LimitsGuideFolders] {
            rows.push(line(language::string(label), String::new()));
        }
        rows
    }

    fn row_count(&self) -> usize {
        let top = if self.home.is_none() { 2 } else { 1 + self.candidates.len().max(1) };
        top + 4
    }

    /// Handles list navigation, offload confirmation, and Back.
    #[optimize(size)]
    pub fn input(&mut self, frame: &Frame, keys: &Keys) -> bool {
        let had_confirm = self.offload.is_confirming();
        self.prepare(frame.app, true);
        // Drop input meant for a confirm notice that closed.
        if had_confirm && !self.offload.is_confirming() {
            return true;
        }
        if self.offload.is_confirming() {
            if keys.is_pressed(Key::B) {
                self.offload.close_confirm();
            } else if keys.is_pressed(Key::Y)
                && frame.app.plat.knows_titles()
                && self.candidates_stamp == Some(frame.app.plat.titles_stamp())
                && let Some(confirm) = self.offload.confirm.take()
            {
                self.offload.spawn(frame.app, confirm);
            }
            return true;
        }
        if keys.is_pressed(Key::B) {
            return false;
        }
        let total = self.row_count();
        if self.candidates.is_empty() {
            let offset =
                MENU_WINDOW.clamp(keys.scroll.unwrap_or(self.place.offset()) + keys.up_down * MENU_WINDOW.pitch, total);
            self.place.scroll(Some(offset), total, MENU_WINDOW);
            return true;
        }
        let guidance_heading = self.candidates.len() + 1;
        if keys.scroll.is_some() {
            self.place.scroll(keys.scroll, total, MENU_WINDOW);
            if self.place.cursor() == guidance_heading {
                let whole = MENU_WINDOW.whole(self.place.offset(), total);
                let fallback =
                    if whole.contains(&(guidance_heading + 1)) { guidance_heading + 1 } else { self.candidates.len() };
                self.place.jump(fallback, total, MENU_WINDOW);
            }
        }
        if keys.up_down != 0 {
            self.place.step(keys.up_down, total, MENU_WINDOW);
            if self.place.cursor() == guidance_heading {
                self.place.step(keys.up_down.signum(), total, MENU_WINDOW);
            }
            self.reveal_guidance_heading(total);
        }
        if let Some(i) = keys.row {
            let at = (MENU_WINDOW.first(self.place.offset()) + i).min(total - 1);
            if !self.is_heading(at) {
                self.place.tap(i, total, MENU_WINDOW);
                if !self.reloading
                    && let Some(index) = self.place.cursor().checked_sub(1)
                    && let Some(row) = self.candidates.get(index)
                {
                    self.offload.open_confirm(row);
                }
            }
            return true;
        }
        if keys.is_pressed(Key::A)
            && !self.reloading
            && let Some(index) = self.place.cursor().checked_sub(1)
            && let Some(row) = self.candidates.get(index)
        {
            self.offload.open_confirm(row);
        }
        true
    }

    #[optimize(size)]
    pub fn controls(&self) -> Vec<Control> {
        if self.offload.is_confirming() {
            return vec![Control::named(&[Key::Y], Label::ButtonMove), Control::named(&[Key::B], Label::ControlCancel)];
        }
        let move_row = self.selected_actionable().map(|_| Control::named(&[Key::A], Label::ButtonMove));
        let scroll = Control::named(&[Key::Up, Key::Down], Label::ControlScroll);
        move_row.into_iter().chain([scroll, Control::named(&[Key::B], Label::ControlBack)]).collect()
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn top(&self) -> Top {
        let thresholds = language::fill(
            Label::LimitsPairOf,
            &[&plain_of(HOME_MENU_NEAR, HOME_MENU_LIMIT), &plain_of(DSIWARE_NEAR, DSIWARE_LIMIT)],
        );
        let movable = if self.home.is_none() {
            fact(Label::LimitsCanMove, language::UNKNOWN.into(), Tone::Muted)
        } else {
            let tone = if self.candidates.is_empty() {
                Tone::Muted
            } else if self.worst_level() >= Level::Near {
                Tone::Good
            } else {
                Tone::Plain
            };
            fact(Label::LimitsCanMove, language::counted(Label::LimitsMovableCount, self.candidates.len()), tone)
        };
        let rows = vec![
            count_fact(Label::LimitsHomeTitles, self.home),
            count_fact(Label::LimitsDsiwareTitles, self.dsiware),
            free_fact(Label::LimitsFreeHome, self.home),
            free_fact(Label::LimitsFreeDsiware, self.dsiware),
            fact(Label::LimitsThresholds, thresholds, Tone::Muted),
            movable,
        ];
        Top::Readings(Readings { title: language::string(Label::PanelHomeLimits), rows })
    }

    #[inline(never)]
    #[optimize(size)]
    pub fn bottom(&self) -> Bottom {
        if let Some(notice) = self.offload.confirm_bottom() {
            return notice;
        }
        let all = self.rows();
        let total = all.len();
        let offset = MENU_WINDOW.clamp(self.place.offset(), total);
        let touched = MENU_WINDOW.touched(offset, total);
        let first = touched.start;
        let cursor = (!self.candidates.is_empty())
            .then(|| self.place.cursor().checked_sub(first).filter(|&i| i < touched.len()))
            .flatten();
        let rows = all.into_iter().skip(first).take(touched.len()).collect();
        Bottom::Menu(Menu {
            title: language::string(Label::HeadHomeLimits),
            note: String::new(),
            has_back: true,
            rows: List { rows, cursor, first, total },
            shift: MENU_WINDOW.shift(offset),
            actions: Vec::new(),
            header: None,
            picker: None,
        })
    }
}
