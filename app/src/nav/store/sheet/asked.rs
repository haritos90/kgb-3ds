//! A question a run asks before it goes on.

use std::sync::Arc;

use server::paths::name;
use server::store::follow::{Ask, Follow, Listed, Phase, Question};
use server::store::place;
use ui::Label;
use ui::model::{FactGroup, Line, Pair, Prompt, Tone};
use ui::screens;

use super::{Outcome, asking, confirm, more};
use crate::language;
use crate::nav::fact_page::{fact, group};
use crate::nav::store::deeds::{is_in_root, listed};

pub struct Asked {
    run: Arc<Follow>,
    question: Question,
    /// Its run changes nothing but its app's own files.
    is_plain: bool,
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
fn names(of: &Listed, tone: Tone) -> Vec<Line> {
    let (start, others) = sorted(of);
    let rest = of.count - start.len();
    let [start, others] = [start, others].map(|paths| paths.into_iter().map(|path| name(path)).collect::<Vec<_>>());
    let start_names = screens::listed_all(&start, language::current());
    let others = screens::listed_first(&others, rest, language::locale());
    [start_names, others].into_iter().filter(|line| !line.is_empty()).map(|line| Line::alone(line, tone)).collect()
}

/// Each path in full, then how many more there are.
fn paths(label: Label, of: &Listed) -> Vec<Pair> {
    listed(label, of.first.iter().cloned().chain(more(of.count, of.first.len())))
}

/// The words of `ask`; each kind is one arm.
fn wording(ask: &Ask) -> Wording {
    let ends = || Line::alone(language::text(Label::PromptCancelEnds), Tone::Muted);
    match ask {
        Ask::Remove(of) => Wording {
            title: Label::PromptDeleteTitle,
            lines: names(of, Tone::Plain)
                .into_iter()
                .chain([Line::alone(language::counted(Label::PromptFoldersMany, of.count), Tone::Bad)])
                .collect(),
            no: Label::ButtonKeep,
            yes: Label::ButtonDelete,
            is_dangerous: true,
            facts: group(Label::GroupGoes, paths(Label::FactDeletesFolder, of)),
        },
        Ask::Guarded(of) => {
            let (start, system) = sorted(of);
            // Files past the list may be of either kind.
            let is_start = system.is_empty() && of.count == start.len();
            let each = |label, paths: Vec<&String>| listed(label, paths.into_iter().cloned());
            let rest = more(of.count, of.first.len()).map(|more| Pair::new(String::new(), more));
            let files = [each(Label::FactStartFile, start), each(Label::FactSystemFile, system)].concat();
            Wording {
                title: if is_start { Label::PromptChangeStart } else { Label::PromptChangeSystem },
                lines: names(of, Tone::Warn).into_iter().chain([ends()]).collect(),
                no: Label::ButtonCancel,
                yes: Label::ButtonContinue,
                is_dangerous: true,
                facts: group(Label::GroupPlan, files.into_iter().chain(rest).collect()),
            }
        }
        Ask::Lost(of) => Wording {
            title: Label::PromptWithoutUndo,
            lines: names(of, Tone::Plain)
                .into_iter()
                .chain([Line::alone(language::counted(Label::PromptModsForever, of.count), Tone::Bad), ends()])
                .collect(),
            no: Label::ButtonCancel,
            yes: Label::ButtonContinue,
            is_dangerous: true,
            facts: group(Label::GroupGoes, paths(Label::FactLost, of)),
        },
        Ask::Store { text, name } => {
            let paragraphs = || text.lines().filter(|line| !line.trim().is_empty());
            let words = listed(Label::FactNote, paragraphs().map(Into::into));
            let about = name.iter().map(|name| fact(Label::FactAnswer, name.as_str()));
            Wording {
                title: Label::PromptStoreAsks,
                lines: paragraphs().map(|line| Line::alone(line, Tone::Plain)).collect(),
                no: Label::ButtonNo,
                yes: Label::ButtonYes,
                is_dangerous: false,
                facts: group(Label::GroupQuestion, words.into_iter().chain(about).collect()),
            }
        }
    }
}

impl Asked {
    /// The question the first waiting run of `runs` asks.
    pub fn next(runs: Vec<Arc<Follow>>, is_plain: impl Fn(&Follow) -> bool) -> Option<Asked> {
        runs.into_iter().find_map(|run| match run.look().phase {
            Phase::Asking(question) => Some(Asked { is_plain: is_plain(&run), run, question }),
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
        let Wording { title, lines, no, yes, is_dangerous, .. } = wording(&self.question.ask);
        let asked = asking(language::text(title), &self.run.app, no);
        Prompt {
            lines: screens::sheet_lines(lines, language::current()),
            confirm: Some(confirm(yes)),
            is_dangerous,
            ..asked
        }
    }

    pub(super) fn groups(&self) -> Vec<FactGroup> {
        let (app, script) = (self.run.app.as_str(), self.run.script.as_str());
        let run = vec![fact(Label::GroupApp, app), fact(Label::FactDownload, script)];
        vec![group(Label::GroupHomebrew, run), wording(&self.question.ask).facts]
    }
}
