//! The sheet before every update runs.

use server::failure::Fault;
use server::store::Standing;
use server::store::note::Origin;
use ui::Label;
use ui::lang::capitalized;
use ui::model::{FactGroup, Line, Pair, Prompt, Tone};
use ui::screens;

use super::{Need, Outcome, Reading, asking, confirm, failed, unread};
use crate::language;
use crate::nav::fact_page::{group, toned_group};
use crate::nav::store::deeds;
use crate::nav::store::orders::{Left, Offered, Placing, Ready, Wanted};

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

/// Why an app does not go with the rest.
#[optimize(size)]
fn reason(left: &Left) -> String {
    match left {
        Left::Choice => language::string(Label::ValueNeedsChoice),
        Left::Form => language::string(Label::ValueOtherForm),
        Left::Note => language::string(Label::ValueReadNote),
        Left::TakesOthers => language::string(Label::ValueTakesOthers),
        Left::Shares(app) => language::fill(Label::ValueSharesWith, &[app]),
        Left::NotOffered => language::string(Label::ValueNotOffered),
        Left::Fault(fault) | Left::Unread(fault) => capitalized(&language::cause(fault)),
    }
}

impl Every {
    pub fn new(apps: Vec<Wanted>) -> Every {
        Every { apps, ready: Reading::Waiting }
    }

    /// The one store of its apps.
    pub(super) fn origin(&self) -> Option<&Origin> {
        self.apps.first().map(|wanted| &wanted.origin)
    }

    pub(super) fn need(&self) -> Option<Need> {
        matches!(self.ready, Reading::Waiting).then(|| Need::Every(self.apps.clone()))
    }

    pub(super) fn show(&mut self, ready: Vec<Ready>) {
        self.ready = Reading::Read(ready);
    }

    /// Keeps the updates `listed` still finds; false without any.
    pub(super) fn relist(&mut self, listed: impl Fn(&Wanted) -> Option<Wanted>) -> bool {
        let found = self.apps.iter().filter_map(listed);
        self.apps = found.filter(|wanted| wanted.standing == Standing::Update).collect();
        !self.apps.is_empty()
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

    /// What kept every app from being read, if none goes.
    fn unread(&self) -> Option<&Fault> {
        if self.going().next().is_some() {
            return None;
        }
        self.read().iter().find_map(|(_, found)| if let Err(Left::Unread(fault)) = found { Some(fault) } else { None })
    }

    /// Whether anything that goes changes files of others.
    pub(super) fn is_for_console(&self) -> bool {
        self.going().any(|(_, offered)| !offered.is_plain())
    }

    #[optimize(size)]
    pub(super) fn confirmed(&mut self) -> Outcome {
        let mut going: Vec<_> = self.going().collect();
        // They may ask, and undo gives up its oldest first.
        going.sort_by_key(|(_, offered)| !offered.by_hand.is_empty());
        let placings: Vec<Placing> = going.iter().filter_map(|(wanted, offered)| offered.order(wanted, &[])).collect();
        if !placings.is_empty() {
            return Outcome::Install(placings);
        }
        if self.unread().is_none() {
            return Outcome::Stay;
        }
        self.ready = Reading::Waiting;
        Outcome::Again
    }

    #[optimize(size)]
    pub(super) fn prompt(&self) -> Prompt {
        let going: Vec<&str> = self.going().map(|(wanted, _)| wanted.app.as_str()).collect();
        let all = || self.apps.iter().map(|wanted| wanted.app.as_str()).collect();
        let names: Vec<&str> = if going.is_empty() { all() } else { going.clone() };
        let named_apps = screens::listed(&names, language::locale());
        let title = language::counted(Label::PromptUpdateMany, names.len());
        let asked = asking(&title, &named_apps, Label::ButtonCancel);
        if !matches!(self.ready, Reading::Read(_)) {
            return unread(asked, &self.ready);
        }
        if let Some(fault) = self.unread() {
            return Prompt { lines: failed(fault), confirm: Some(confirm(Label::ButtonTryAgain)), ..asked };
        }
        let mut changes = Vec::new();
        for (_, offered) in self.going() {
            changes.extend(deeds::named(offered));
        }
        let left: Vec<&str> = self.left().map(|(wanted, _)| wanted.app.as_str()).collect();
        let left = named(Label::PlanLeftOut, &left, Tone::Muted);
        if going.is_empty() {
            let left = left.map_or_default(|line| line.text);
            let above = Line::alone(language::text(Label::PlanGoesOn), Tone::Muted);
            let asked = asking(language::text(Label::PromptUpdateNone), &left, Label::ButtonBack);
            return Prompt { lines: vec![above], ..asked };
        }
        let mut lines = deeds::lines(&changes);
        if let Some(left) = left {
            lines.push(left);
        }
        let lines = screens::sheet_lines(lines, language::current());
        let replaces = self.going().any(|(_, offered)| !offered.agreed.folders.is_empty());
        let button = if replaces { Label::ButtonReplace } else { Label::ButtonUpdate };
        Prompt { lines, confirm: Some(confirm(button)), ..asked }
    }

    #[optimize(size)]
    pub(super) fn groups(&self) -> Vec<FactGroup> {
        let mut items = Vec::new();
        if matches!(self.ready, Reading::Waiting) {
            for wanted in &self.apps {
                items.push((Pair::new(wanted.app.clone(), language::PENDING), Tone::Plain));
            }
        }
        for (wanted, offered) in self.going() {
            items.push((Pair::new(wanted.app.clone(), offered.script.name.clone()), Tone::Plain));
            items.extend(deeds::facts(&deeds::named(offered)));
        }
        let first = toned_group(Label::StoreUpdateAll, items);
        let first = match self.apps.first() {
            Some(wanted) if !wanted.store.is_empty() => FactGroup { heading: wanted.store.clone(), ..first },
            _ => first,
        };
        let stays = |(wanted, left): (&Wanted, &Left)| Pair::new(wanted.app.clone(), reason(left));
        vec![first, group(Label::GroupLeftOut, self.left().map(stays).collect())]
    }
}
