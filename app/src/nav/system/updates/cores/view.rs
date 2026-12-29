//! Core templates row and top-screen breakdown formatting.

use server::config::Settings;
use server::retroarch::Core;
use server::time;
use ui::Label;
use ui::model::{Fact, MenuRow, Opens, Tone};
use ui::screens::FACT_ROWS;

use super::CoreState;
use crate::language;
use crate::nav::Frame;

/// One outdated core batch formatted for the top screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreBatchSummary {
    pub core: String,
    pub from_min: u16,
    pub from_max: u16,
    pub target_ver: u16,
    pub games: usize,
}

/// In-memory summary of core template update state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CoreView {
    pub available: bool,
    pub state: CoreState,
    pub checked_at: Option<u64>,
    pub titles_known: bool,
    pub game_count: usize,
    pub batches: Vec<CoreBatchSummary>,
}

/// What pressing A does on the Core templates row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::nav::system::updates) enum CoreAct {
    Check,
    Update,
}

impl CoreAct {
    pub(in crate::nav::system::updates) fn label(self) -> Label {
        match self {
            CoreAct::Check => Label::ControlCheck,
            CoreAct::Update => Label::ControlUpdate,
        }
    }
}

#[optimize(size)]
fn core_display(core_key: &str) -> &str {
    match Core::by_key(core_key) {
        Some(core) => core.short_name(),
        None => core_key,
    }
}

#[optimize(size)]
fn short_when(at: u64, settings: &Settings) -> String {
    if time::is_same_day(at, time::now()) {
        language::clock(at, settings.time)
    } else {
        language::date(at, settings.date)
    }
}

impl CoreView {
    /// Action available when pressing A on Core templates.
    #[optimize(size)]
    pub(in crate::nav::system::updates) fn action(&self) -> Option<CoreAct> {
        if !self.available || matches!(self.state, CoreState::Checking | CoreState::Updating) {
            return None;
        }
        if matches!(self.state, CoreState::Failed(_)) {
            return Some(CoreAct::Check);
        }
        if self.checked_at.is_some() && self.game_count > 0 { Some(CoreAct::Update) } else { Some(CoreAct::Check) }
    }

    /// Bottom-screen menu row for Core templates.
    #[inline(never)]
    #[optimize(size)]
    pub(in crate::nav::system::updates) fn row(&self, settings: &Settings) -> MenuRow {
        let (value, tone) = if self.available {
            match &self.state {
                CoreState::Checking => (language::string(Label::ClocksChecking), Tone::Muted),
                CoreState::Updating => (language::string(Label::ValueCoresUpdating), Tone::Muted),
                CoreState::Failed(fault) => (language::cause(fault), Tone::Warn),
                CoreState::Idle | CoreState::Ok => match self.checked_at {
                    None => (language::string(Label::ValueNeverChecked), Tone::Muted),
                    Some(at) if self.game_count > 0 => {
                        let fills = [language::count(self.game_count as u64), short_when(at, settings)];
                        let text = language::counted_with(
                            Label::ValueHomebrewFound,
                            self.game_count,
                            &fills.each_ref().map(String::as_str),
                        );
                        (text, Tone::Good)
                    }
                    Some(at) if self.titles_known => {
                        (language::fill(Label::ValueUpToDate, &[&short_when(at, settings)]), Tone::Muted)
                    }
                    Some(at) => (language::fill(Label::ValueCheckedAt, &[&short_when(at, settings)]), Tone::Muted),
                },
            }
        } else {
            (language::string(Label::ValueCoresUnavailable), Tone::Muted)
        };
        MenuRow {
            name: language::string(Label::MenuCheckCores),
            value,
            note: String::new(),
            tone,
            opens: Opens::Nothing,
            is_enabled: self.available,
        }
    }

    /// Single summary fact line for the Updates top screen.
    #[inline(never)]
    #[optimize(size)]
    pub(in crate::nav::system::updates) fn fact(&self, settings: &Settings) -> Fact {
        let (value, tone) = if self.available {
            match (&self.state, self.checked_at) {
                (CoreState::Failed(fault), _) => (language::cause(fault), Tone::Warn),
                (_, Some(at)) => {
                    let moment = language::moment(at, settings.date, settings.time);
                    (language::fill(Label::ValueCheckedAt, &[&moment]), Tone::Plain)
                }
                (_, None) => (language::string(Label::SettingNever), Tone::Muted),
            }
        } else {
            (language::string(Label::ValueCoresUnavailable), Tone::Muted)
        };
        Fact { label: language::string(Label::FactCores), value, tone, mark: None }
    }

    /// Whether selecting Core templates shows per-core breakdown facts.
    pub(in crate::nav::system::updates) fn shows_breakdown(&self) -> bool {
        self.available
            && matches!(self.state, CoreState::Idle | CoreState::Ok)
            && self.checked_at.is_some()
            && !self.batches.is_empty()
    }

    /// Top-screen checked time plus per-core update breakdown.
    #[inline(never)]
    #[optimize(size)]
    pub(in crate::nav::system::updates) fn breakdown_facts(&self, frame: &Frame) -> Vec<Fact> {
        let checked = self.fact(&frame.settings);
        let limit = FACT_ROWS.saturating_sub(1);
        let shown = if self.batches.len() > limit { limit - 1 } else { self.batches.len() };
        let mut rows = Vec::with_capacity(1 + shown + usize::from(self.batches.len() > limit));
        rows.push(checked);
        for batch in &self.batches[..shown] {
            let from = if batch.from_min == batch.from_max {
                format!("v{}", batch.from_min)
            } else {
                format!("v{}–v{}", batch.from_min, batch.from_max)
            };
            let to = format!("v{}", batch.target_ver);
            let change = language::fill(Label::JobVersionChange, &[&from, &to]);
            let count = language::count(batch.games as u64);
            let value = language::counted_with(Label::ValueCoreUpdateBatch, batch.games, &[&change, &count]);
            rows.push(Fact { label: core_display(&batch.core).to_string(), value, tone: Tone::Good, mark: None });
        }
        if self.batches.len() > limit {
            let rest = language::count((self.batches.len() - shown) as u64);
            let label = language::fill(Label::HomeAndMore, &[&rest]);
            rows.push(Fact { label, value: String::new(), tone: Tone::Muted, mark: None });
        }
        rows
    }
}
