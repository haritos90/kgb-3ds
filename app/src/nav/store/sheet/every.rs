//! The sheet before every update runs.

use server::store::Order;
use ui::Label;
use ui::lang::capitalized;
use ui::model::{FactGroup, Line, Pair, Prompt, Tone};
use ui::screens;

use super::{Need, Outcome, Reading, asking, confirm, unread};
use crate::language;
use crate::nav::fact_page::group;
use crate::nav::store::deeds;
use crate::nav::store::placing::{Left, Offered, Ready, Wanted};

/// Apps with an update, and those that need no choice.
pub struct Every {
    apps: Vec<Wanted>,
    ready: Reading<Vec<Ready>>,
}

/// `apps` in one line, named by `label`.
fn named(label: Label, apps: &[&str], tone: Tone) -> Option<Line> {
    let line = || screens::naming(label, apps, apps.len(), language::locale());
    (!apps.is_empty()).then(|| Line::alone(line(), tone))
}

impl Every {
    pub fn new(apps: Vec<Wanted>) -> Every {
        Every { apps, ready: Reading::Waiting }
    }

    pub(super) fn need(&self) -> Option<Need> {
        matches!(self.ready, Reading::Waiting).then(|| Need::Every(self.apps.clone()))
    }

    pub(super) fn show(&mut self, ready: Vec<Ready>) {
        self.ready = Reading::Read(ready);
    }

    fn read(&self) -> &[Ready] {
        if let Reading::Read(ready) = &self.ready { ready } else { &[] }
    }

    /// Each app that goes, with its script.
    fn going(&self) -> impl Iterator<Item = (&Wanted, &Offered)> {
        self.read().iter().filter_map(|(wanted, found)| Some((wanted, found.as_ref().ok()?)))
    }

    fn left(&self) -> impl Iterator<Item = (&Wanted, &Left)> {
        self.read().iter().filter_map(|(wanted, found)| Some((wanted, found.as_ref().err()?)))
    }

    /// Whether any script that goes changes start-up or system files.
    pub(super) fn is_warning(&self) -> bool {
        self.going().filter_map(|(_, offered)| offered.plan()).any(|plan| !plan.guarded().is_empty())
    }

    pub(super) fn confirmed(&mut self) -> Outcome {
        let orders: Vec<Order> = self.going().filter_map(|(wanted, offered)| offered.order(wanted)).collect();
        if orders.is_empty() { Outcome::Stay } else { Outcome::Install(orders) }
    }

    pub(super) fn prompt(&self) -> Prompt {
        let going: Vec<&str> = self.going().map(|(wanted, _)| wanted.app.as_str()).collect();
        let is_read = matches!(self.ready, Reading::Read(_));
        let all = || self.apps.iter().map(|wanted| wanted.app.as_str()).collect();
        let names: Vec<&str> = if is_read { going.clone() } else { all() };
        let title = language::counted(Label::PromptUpdateMany, names.len());
        let asked = asking(&title, &screens::listed(&names, language::locale()), Label::ButtonCancel);
        if !is_read {
            return unread(asked, &self.ready);
        }
        let plans = self.going().filter_map(|(_, offered)| offered.plan());
        let warned: Vec<_> = plans.flat_map(deeds::guarded).collect();
        let left: Vec<&str> = self.left().map(|(wanted, _)| wanted.app.as_str()).collect();
        let lines = deeds::lines(&warned).into_iter().chain(named(Label::PlanLeftOut, &left, Tone::Muted)).collect();
        let lines = screens::sheet_lines(lines, language::current());
        Prompt { lines, confirm: (!going.is_empty()).then(|| confirm(Label::ButtonUpdate)), ..asked }
    }

    pub(super) fn groups(&self) -> Vec<FactGroup> {
        let goes = |(wanted, offered): (&Wanted, &Offered)| {
            let script = Pair::new(wanted.app.clone(), offered.script.name.clone());
            let warned: Vec<_> = offered.plan().into_iter().flat_map(deeds::guarded).collect();
            [script].into_iter().chain(deeds::facts(&warned)).collect::<Vec<_>>()
        };
        let stays = |(wanted, left): (&Wanted, &Left)| {
            let why = match left {
                Left::Choice => language::string(Label::ValueNeedsChoice),
                Left::Fault(fault) => capitalized(&language::cause(fault)),
            };
            Pair::new(wanted.app.clone(), why)
        };
        let waiting = self.apps.iter().filter(|_| self.read().is_empty());
        let waiting = waiting.map(|wanted| Pair::new(wanted.app.clone(), language::PENDING));
        vec![
            group(Label::StoreUpdateAll, waiting.chain(self.going().flat_map(goes)).collect()),
            group(Label::GroupLeftOut, self.left().map(stays).collect()),
        ]
    }
}
