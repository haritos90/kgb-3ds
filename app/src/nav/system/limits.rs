//! HOME Menu and DSiWare slot gauges, summary, and detail page.

use server::emu::limits::{
    self, Candidate, Count, DSIWARE_LIMIT, DSIWARE_NEAR, HOME_MENU_LIMIT, HOME_MENU_NEAR, Level, Packaging,
};
use server::platform::{Media, Title};
use ui::Label;
use ui::model::{Bottom, Fact, Gauge, Key, List, Menu, MenuRow, Opens, Readings, Tone, Top};
use ui::screens::MENU_WINDOW;

use crate::app::App;
use crate::language;
use crate::nav::{Control, Keys};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
enum CandidateKind {
    RomIcon,
    Forwarder,
    DsiWareForwarder,
}

impl CandidateKind {
    fn label(self) -> Label {
        match self {
            CandidateKind::RomIcon => Label::LimitsTagRomIcon,
            CandidateKind::Forwarder => Label::LimitsTagForwarder,
            CandidateKind::DsiWareForwarder => Label::LimitsTagDsiware,
        }
    }
}

struct CandidateRow {
    title_id: u64,
    media: Media,
    name: String,
    kind: CandidateKind,
}

/// Cached non-blocking snapshot of HOME Menu and DSiWare slot limits.
#[derive(Default)]
pub(super) struct Limits {
    budget_stamp: Option<u32>,
    candidates_stamp: Option<u32>,
    home: Option<Count>,
    dsiware: Option<Count>,
    candidates: Vec<CandidateRow>,
    offset: i32,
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

#[optimize(size)]
fn collect_candidates(titles: &[Title]) -> Vec<CandidateRow> {
    let mut rows: Vec<CandidateRow> = Vec::new();
    for title in titles {
        let Some(media) = title.media else { continue };
        let packaging = limits::packaging_of(title);
        let has_backing_rom = title.starts.as_deref().is_some_and(|starts| starts.is_there == Some(true));
        if !limits::is_offload_eligible(&Candidate { title, packaging, has_backing_rom }) {
            continue;
        }
        if rows.iter().any(|row| row.title_id == title.id && row.media == media) {
            continue;
        }
        let name = if title.name.is_empty() { format!("{:016X}", title.id) } else { title.name.clone() };
        let kind = if limits::is_dsiware_slot(title) {
            CandidateKind::DsiWareForwarder
        } else if packaging == Packaging::RomOutsideForwarder {
            CandidateKind::Forwarder
        } else {
            CandidateKind::RomIcon
        };
        rows.push(CandidateRow { title_id: title.id, media, name, kind });
    }
    for mut index in 1..rows.len() {
        while index > 0 {
            let (prev, curr) = (&rows[index - 1], &rows[index]);
            if prev.name.cmp(&curr.name).then(prev.title_id.cmp(&curr.title_id)).is_le() {
                break;
            }
            rows.swap(index - 1, index);
            index -= 1;
        }
    }
    rows
}

impl Limits {
    /// Opens the detail page scrolled to the top.
    pub fn open(&mut self) {
        self.offset = 0;
    }

    /// Refreshes cached counts from already-scanned titles without blocking.
    #[optimize(size)]
    pub fn prepare(&mut self, app: &App, wants_candidates: bool) {
        if !app.plat.knows_titles() {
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
            return;
        }
        let refreshed = app.plat.with_known_titles_now(|titles, is_whole| {
            let budget = need_budget.then(|| {
                let counted = limits::budget(titles, &[]);
                (counted.home, is_whole.then_some(counted.dsiware))
            });
            let candidates = need_candidates.then(|| collect_candidates(titles));
            (budget, candidates)
        });
        if let Some((budget, candidates)) = refreshed {
            if let Some((home, dsiware)) = budget {
                self.budget_stamp = Some(stamp);
                self.home = Some(home);
                self.dsiware = dsiware;
            }
            if let Some(candidates) = candidates {
                self.candidates_stamp = Some(stamp);
                self.candidates = candidates;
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
                for candidate in &self.candidates {
                    rows.push(line(candidate.name.clone(), language::string(candidate.kind.label())));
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

    /// Scrolls the detail list; returns false on Back.
    pub fn input(&mut self, keys: &Keys) -> bool {
        if keys.is_pressed(Key::B) {
            return false;
        }
        let total = self.row_count();
        self.offset = MENU_WINDOW.clamp(keys.scroll.unwrap_or(self.offset) + keys.up_down * MENU_WINDOW.pitch, total);
        true
    }

    #[optimize(size)]
    pub fn controls() -> Vec<Control> {
        vec![Control::named(&[Key::Up, Key::Down], Label::ControlScroll), Control::named(&[Key::B], Label::ControlBack)]
    }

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

    #[optimize(size)]
    pub fn bottom(&self) -> Bottom {
        let all = self.rows();
        let total = all.len();
        let offset = MENU_WINDOW.clamp(self.offset, total);
        let touched = MENU_WINDOW.touched(offset, total);
        let first = touched.start;
        let rows = all.into_iter().skip(first).take(touched.len()).collect();
        Bottom::Menu(Menu {
            title: language::string(Label::HeadHomeLimits),
            note: String::new(),
            has_back: true,
            rows: List { rows, cursor: None, first, total },
            shift: MENU_WINDOW.shift(offset),
            actions: Vec::new(),
            header: None,
            picker: None,
        })
    }
}
