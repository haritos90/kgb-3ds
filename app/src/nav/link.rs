//! Remote install: its chooser, question and install.

use std::sync::Arc;

use server::failure::{Failure, Fault};
use server::install::link::{MOST_LINK_BYTES, Verdict, asked_site, last_part, logged};
use server::platform::Worker;
use server::state::{Note, State};
use ui::Label;
use ui::model::{Choice, Command, Key, Line, LineField, Prompt, Tone};
use ui::screens::{self, NameRoom};

use super::confirm::Ask;
use super::files::prompts::{self, Blocked};
use super::{Effect, Refusals};
use crate::app::App;
use crate::language;

#[cfg(test)]
mod tests;

/// What the keyboard holds when it opens.
const TYPED_START: &str = "https://";
/// Rows for the question's links, and for the kept ones.
const QUESTION_ROWS: usize = 5;
const KEPT_ROWS: usize = 2;
/// The chooser's keys; Y types, as prompts confirm with Y.
pub const SCAN: Key = Key::A;
pub const TYPE: Key = Key::Y;
pub const LAST: Key = Key::X;

/// Opens the chooser: scan, type, or the last links again.
pub fn open(app: &App) -> Effect {
    Effect::Ask(choosing(app))
}

/// The chooser, with cached links while refreshing off-thread.
pub fn choosing(app: &App) -> Ask {
    Ask::LinkFrom { last: app.refresh_last_links() }
}

/// A chooser button; dimmed unless `is_enabled`.
pub(super) fn button(key: Key, label: Label, is_enabled: bool) -> Choice {
    let label = language::string(label);
    Choice { label, value: String::new(), tone: Tone::Plain, is_on: false, is_enabled, key: Some(key) }
}

/// The chooser; Last link stays, dimmed, while none is kept.
pub fn chooser(last: Option<&str>) -> Prompt {
    let kept: Vec<&str> = last.map_or_else(Vec::new, |links| links.lines().collect());
    let choices = vec![
        button(SCAN, Label::ButtonScanCode, true),
        button(TYPE, Label::ButtonTypeLink, true),
        button(LAST, Label::ButtonLastLink, !kept.is_empty()),
    ];
    Prompt { choices, ..prompts::base(language::text(Label::PromptRemoteInstall), "", rows(&kept, KEPT_ROWS)) }
}

/// The line a link is typed on.
pub fn line() -> LineField {
    LineField::new(TYPED_START, language::text(Label::KeyboardLink), MOST_LINK_BYTES)
}

/// Typed, kept or scanned links: the question, or why not.
pub fn entry(app: &App, text: &str) -> Ask {
    let verdicts = match app.check_links(text) {
        Ok(verdicts) => verdicts,
        Err(fault) => return refused(app, "", fault),
    };
    if let Some(Verdict { link, refused: Some(fault) }) = verdicts.iter().find(|verdict| verdict.refused.is_some()) {
        return refused(app, link, fault.clone());
    }
    Ask::InstallLinks { links: verdicts.into_iter().map(|verdict| verdict.link).collect() }
}

/// Logs why `link` is refused and queues the blocked prompt.
pub(super) fn block_refused(state: &State, refusals: &Refusals, link: &str, fault: Fault) {
    let failure = fault.failure;
    let name = logged(link).into_owned();
    state.log(Note::install_refused(&name, fault));
    refusals.block(&name, Blocked::Install(failure));
}

/// Logs why `link` is refused; the prompt says so.
pub(super) fn refused(app: &App, link: &str, fault: Fault) -> Ask {
    let failure = fault.failure;
    let name = logged(link).into_owned();
    app.state.log(Note::install_refused(&name, fault));
    Ask::Blocked { name, why: Blocked::Install(failure) }
}

/// Up to `most` link rows, then how many more.
fn rows<S: AsRef<str>>(links: &[S], most: usize) -> Vec<Line> {
    // A lone link: its site, then its name below.
    if let [link] = links
        && let Some(site) = asked_site(link.as_ref())
    {
        let name = Some(last_part(link.as_ref())).filter(|name| !name.is_empty());
        return [Line::link(site, "")]
            .into_iter()
            .chain(name.map(|name| Line::new(screens::file_name(&name, NameRoom::Heading), Tone::Plain)))
            .collect();
    }
    let fits = if links.len() <= most { links.len() } else { most - 1 };
    let row = |link: &S| match asked_site(link.as_ref()) {
        Some(site) => Line::link(site, last_part(link.as_ref())),
        None => Line::new(logged(link.as_ref()), Tone::Plain),
    };
    let more = links.len() - fits;
    let more = (more > 0)
        .then(|| Line::new(language::fill(Label::HomeAndMore, &[&language::count(more as u64)]), Tone::Muted));
    links[..fits].iter().map(row).chain(more).collect()
}

/// Asks before the links are fetched and installed.
pub fn question(links: &[String]) -> Prompt {
    let title = match links.len() {
        1 => language::string(Label::PromptInstallOne),
        many => language::counted(Label::PromptInstallMany, many),
    };
    Prompt {
        confirm: Some(Command::new(Key::A, language::string(Label::ButtonInstall))),
        ..prompts::base(&title, "", rows(links, QUESTION_ROWS))
    }
}

/// Queues the links off-thread, `linking` held; a refusal raises Blocked.
pub fn install(app: &App, links: &[String], linking: Arc<()>) {
    let text = links.join("\n");
    let (open, state, refusals) = (app.installer_opener(), app.state.clone(), app.refusals.clone());
    let started = app.plat.spawn(
        Worker::Lane,
        Box::new(move || {
            let queued = open().map_err(Fault::from).and_then(|installer| installer.install_links(&text));
            match queued {
                Ok(verdicts) => {
                    if let Some((link, fault)) =
                        verdicts.into_iter().find_map(|verdict| Some((verdict.link, verdict.refused?)))
                    {
                        block_refused(&state, &refusals, &link, fault);
                    }
                }
                Err(fault) => block_refused(&state, &refusals, "", fault),
            }
            drop(linking);
        }),
    );
    if started.is_err() {
        block_refused(&app.state, &app.refusals, "", Fault::from(Failure::NoThread));
    }
}
