//! A question a run asks before it goes on.

use std::sync::Arc;

use server::paths::name;
use server::store::follow::{Ask, Changed, Follow, Held, Listed, Phase, Question, Replaced, Theirs};
use server::store::note::Origin;
use server::store::sources::called;
use server::store::{place, script};
use server::title_id;
use ui::Label;
use ui::model::{FactGroup, Line, Pair, Prompt, Tone};
use ui::screens;

use super::{Outcome, asking, confirm, more, of_store};
use crate::app::App;
use crate::language;
use crate::nav::fact_page::{fact, group, toned_group};
use crate::nav::store::deeds::{is_in_root, listed};

pub struct Asked {
    run: Arc<Follow>,
    question: Question,
    /// Its run changes nothing but its app's own files.
    is_plain: bool,
    /// The added store it is from, by name.
    store: String,
}

/// How one kind of question reads on both screens.
struct Wording {
    title: Label,
    lines: Vec<Line>,
    no: Label,
    yes: Label,
    is_dangerous: bool,
    /// What it is about, in full.
    facts: FactGroup,
}

/// The start-up files `of` lists, `/boot.firm` first, and the others.
fn sorted(of: &Listed) -> (Vec<&String>, Vec<&String>) {
    let (mut start, others): (Vec<&String>, Vec<&String>) =
        of.first.iter().partition(|path| place::is_start_file(path));
    start.sort_by_key(|path| !is_in_root(path));
    (start, others)
}

/// What a question is about; every start-up file shows.
#[optimize(size)]
fn names(of: &Listed, tone: Tone) -> Vec<Line> {
    let (start, others) = sorted(of);
    let rest = of.count - start.len();
    let [start, others] = [start, others].map(|paths| paths.into_iter().map(|path| name(path)).collect::<Vec<_>>());
    let start_names = screens::listed_all(&start, language::current());
    let others = screens::listed_first(&others, rest, language::locale());
    [start_names, others].into_iter().filter(|line| !line.is_empty()).map(|line| Line::alone(line, tone)).collect()
}

/// Each path that goes, in red, then how many more.
fn going(label: Label, of: &Listed) -> FactGroup {
    let mut items = of.first.clone();
    if let Some(rest) = more(of.count, of.first.len()) {
        items.push(rest);
    }
    let paths = listed(label, items);
    toned_group(Label::GroupGoes, paths.into_iter().map(|path| (path, Tone::Bad)).collect())
}

fn ends() -> Line {
    Line::alone(language::text(Label::PromptCancelEnds), Tone::Muted)
}

/// A package over an installed title, which undo cannot keep.
#[optimize(size)]
fn replacing(of: &Replaced) -> Wording {
    let name = of.name.clone().unwrap_or_else(|| title_id::hex(of.title).to_string());
    let [installed, package] = [of.installed, of.package].map(|version| version.to_string());
    let change = language::fill(Label::JobVersionChange, &[&installed, &package]);
    let replaces = Line::alone(language::fill(Label::PlanReplaces, &[&name]), Tone::Bad);
    let versions = Line::alone(change.clone(), if of.is_older() { Tone::Warn } else { Tone::Plain });
    let forever = Line::alone(language::counted(Label::PromptModsForever, 1), Tone::Bad);
    let mut facts = vec![(fact(Label::FactLoses, name), Tone::Bad), (Pair::new(String::new(), change), Tone::Bad)];
    if let Some(holder) = &of.holder {
        facts.push((fact(Label::GroupApp, holder.app.as_str()), Tone::Plain));
    }
    Wording {
        title: Label::PromptStoreAsks,
        lines: vec![replaces, versions, forever, ends()],
        no: Label::ButtonCancel,
        yes: Label::ButtonContinue,
        is_dangerous: true,
        facts: toned_group(Label::GroupPlan, facts),
    }
}

/// A package that adds to a game of others.
fn joining(of: &Changed) -> Wording {
    let id = title_id::hex(of.game).to_string();
    let name = of.name.as_ref().unwrap_or(&id);
    let changes = Line::alone(language::fill(Label::PlanChangesGame, &[name]), Tone::Warn);
    let mut facts = Vec::new();
    if let Some(named) = &of.name {
        facts.push(fact(Label::GroupGame, named.as_str()));
    }
    facts.push(fact(Label::FactTitleId, id.as_str()));
    Wording {
        title: Label::PromptStoreAsks,
        lines: vec![changes, ends()],
        no: Label::ButtonCancel,
        yes: Label::ButtonContinue,
        is_dangerous: true,
        facts: group(Label::GroupPlan, facts),
    }
}

/// How many of `count` files undo cannot bring back.
fn lost(files: usize, count: usize) -> Option<Line> {
    let label = if files == count { Label::PromptModsForever } else { Label::PromptSomeForever };
    (files > 0).then(|| Line::alone(language::counted(label, files), Tone::Bad))
}

/// A script of `app` over files not its own.
#[optimize(size)]
fn changing(theirs: &Theirs, app: &str) -> Wording {
    let Theirs { first, count, placed, lost: gone, has_undo, is_replaced } = theirs;
    let counted = |label, count: usize| (count > 0).then(|| Line::alone(language::counted(label, count), Tone::Warn));
    let does = if *is_replaced { Label::PromptWrittenOver } else { Label::PromptReplacedOrDeleted };
    let does = Line::alone(language::counted_with(does, *count, &[app]), Tone::Plain);
    let undone = || has_undo.then(|| Line::alone(language::counted(Label::PromptModsUndo, *count), Tone::Muted));
    let mut lines = Vec::new();
    if let Some(line) = counted(Label::PromptUnplaced, count - placed) {
        lines.push(line);
    }
    if let Some(line) = counted(Label::PromptOfOthers, *placed) {
        lines.push(line);
    }
    lines.push(does);
    if let Some(line) = lost(*gone, *count).or_else(undone) {
        lines.push(line);
    }
    lines.push(ends());
    let of = |held: &Held| match &held.holder {
        Some(holder) => format!("{} · {}", holder.app, held.path),
        None => held.path.clone(),
    };
    let mut facts = Vec::new();
    let mut push_each = |label, is_lost: bool, has_holder: bool| {
        let mut own = Vec::new();
        for held in first {
            if held.is_lost == is_lost && held.holder.is_some() == has_holder {
                own.push(of(held));
            }
        }
        let tone = if is_lost { Tone::Bad } else { Tone::Plain };
        for pair in listed(label, own) {
            facts.push((pair, tone));
        }
    };
    let kept = if *is_replaced { Label::FactReplaces } else { Label::FactFile };
    let last = if *is_replaced { Label::FactLoses } else { Label::FactLost };
    push_each(last, true, false);
    push_each(Label::GroupApp, true, true);
    push_each(Label::GroupApp, false, true);
    push_each(kept, false, false);
    if let Some(rest) = more(*count, first.len()) {
        facts.push((Pair::new(String::new(), rest), Tone::Plain));
    }
    Wording {
        title: if *is_replaced { Label::PromptReplaceFiles } else { Label::PromptChangeFiles },
        // A moved file is neither lost nor always brought back.
        lines,
        no: Label::ButtonCancel,
        yes: if *is_replaced { Label::ButtonReplace } else { Label::ButtonContinue },
        is_dangerous: true,
        facts: toned_group(Label::GroupPlan, facts),
    }
}

/// A store's own question, in its words.
#[optimize(size)]
fn words(text: &str, name: Option<&str>) -> Wording {
    let mut paragraphs = Vec::new();
    let mut lines = Vec::new();
    for line in text.lines() {
        if !line.trim().is_empty() {
            paragraphs.push(line.to_string());
            lines.push(Line::alone(line, Tone::Plain));
        }
    }
    let mut facts = listed(Label::FactNote, paragraphs);
    if let Some(name) = name {
        facts.push(fact(Label::FactAnswer, name));
    }
    Wording {
        title: Label::PromptStoreAsks,
        lines,
        no: Label::ButtonNo,
        yes: Label::ButtonYes,
        is_dangerous: false,
        facts: group(Label::GroupQuestion, facts),
    }
}

/// `wording` as the question about `name`.
fn put(Wording { title, lines, no, yes, is_dangerous, .. }: Wording, name: &str) -> Prompt {
    Prompt {
        lines: screens::sheet_lines(lines, language::current()),
        confirm: Some(confirm(yes)),
        is_dangerous,
        ..asking(language::text(title), name, no)
    }
}

/// A script's `question` before it runs, over the name `about`.
pub(super) fn asked_before(question: &script::Question<'_>, about: &str) -> Prompt {
    put(words(question.text, question.name), about)
}

/// The words of `question` for the page.
pub(super) fn facts_before(question: &script::Question<'_>) -> FactGroup {
    words(question.text, question.name).facts
}

/// The words of `ask`; each kind is one arm.
#[optimize(size)]
fn wording(ask: &Ask, app: &str) -> Wording {
    match ask {
        Ask::Remove(of) => {
            let mut lines = names(of, Tone::Bad);
            lines.push(Line::alone(language::counted(Label::PromptFoldersMany, of.count), Tone::Bad));
            Wording {
                title: Label::PromptDeleteTitle,
                lines,
                no: Label::ButtonKeep,
                yes: Label::ButtonDelete,
                is_dangerous: true,
                facts: going(Label::FactDeletesFolder, of),
            }
        }
        Ask::Guarded(of) => {
            let (start, system) = sorted(of);
            // Files past the list may be of either kind.
            let is_start = system.is_empty() && of.count == start.len();
            let mut files = listed(Label::FactStartFile, start.into_iter().cloned().collect());
            files.extend(listed(Label::FactSystemFile, system.into_iter().cloned().collect()));
            if let Some(rest) = more(of.count, of.first.len()) {
                files.push(Pair::new(String::new(), rest));
            }
            let mut lines = names(of, Tone::Warn);
            lines.push(ends());
            Wording {
                title: if is_start { Label::PromptChangeStart } else { Label::PromptChangeSystem },
                lines,
                no: Label::ButtonCancel,
                yes: Label::ButtonContinue,
                is_dangerous: true,
                facts: group(Label::GroupPlan, files),
            }
        }
        Ask::Lost(of) => {
            let mut lines = names(of, Tone::Bad);
            if let Some(line) = lost(of.count, of.count) {
                lines.push(line);
            }
            lines.push(ends());
            Wording {
                title: Label::PromptWithoutUndo,
                lines,
                no: Label::ButtonCancel,
                yes: Label::ButtonContinue,
                is_dangerous: true,
                facts: going(Label::FactLost, of),
            }
        }
        Ask::Title(of) => replacing(of),
        Ask::Game(of) => joining(of),
        Ask::Theirs(of) => changing(of, app),
        Ask::Store { text, name } => words(text, name.as_deref()),
    }
}

/// The added store's name; a removed one's app stands alone.
fn store_of(app: &App, origin: &Origin) -> String {
    let sources = app.stores.list();
    let source = sources.iter().find(|source| source.id.origin() == *origin);
    match source {
        Some(source) => called(&sources, source, language::current()),
        None if origin.is_signed() => String::new(),
        None => language::string(Label::GroupApp),
    }
}

impl Asked {
    /// The question that the first waiting run asks.
    pub fn next(app: &App, is_plain: impl Fn(&Follow) -> bool) -> Option<Asked> {
        app.store_runs().into_iter().find_map(|run| match run.look().phase {
            Phase::Asking(question) => {
                Some(Asked { is_plain: is_plain(&run), store: store_of(app, &run.origin), run, question })
            }
            _ => None,
        })
    }

    /// Whether it was answered, or its run cancelled.
    pub(super) fn is_over(&self) -> bool {
        !matches!(self.run.look().phase, Phase::Asking(question) if question.number == self.question.number)
    }

    /// Whether a Yes may reach files of others.
    pub(super) fn is_for_console(&self) -> bool {
        !self.is_plain || !matches!(self.question.ask.as_ref(), Ask::Store { .. })
    }

    pub(super) fn answer(&self, is_yes: bool) -> Outcome {
        self.run.answer(self.question.number, is_yes);
        Outcome::Closed
    }

    pub(super) fn prompt(&self) -> Prompt {
        put(wording(&self.question.ask, &self.run.app), &self.run.app)
    }

    pub(super) fn groups(&self) -> Vec<FactGroup> {
        let (app, script) = (self.run.app.as_str(), self.run.script.as_str());
        let run = vec![fact(Label::GroupApp, app), fact(Label::FactDownload, script)];
        vec![of_store(&self.store, run), wording(&self.question.ask, app).facts]
    }
}

#[cfg(test)]
mod tests;
