//! Debug's test crash: its question, refusal and panics.

use server::platform::Worker;
use server::state::Note;
use server::toast::Toast;
use ui::Label;
use ui::model::{Key, Line, Prompt, Tone};

use crate::app::App;
use crate::nav::Ask;
use crate::nav::files::prompts::{self, Blocked};
use crate::nav::{link, restart};
use crate::{crash, language};

#[cfg(test)]
mod tests;

/// The question's keys, by what they crash.
pub const WORKER: Key = Key::A;
pub const SCREEN: Key = Key::Y;

/// The question, or why nothing may crash now.
pub fn ask(app: &App) -> Ask {
    refusal(app).unwrap_or(Ask::TestCrash)
}

/// Names what still runs, which a crash could cut short.
fn refusal(app: &App) -> Option<Ask> {
    let running = restart::running(app);
    let is_busy = !running.is_empty() || app.homebrew.is_running() || app.homebrew.is_writing();
    is_busy.then(|| Ask::Blocked { name: String::new(), why: Blocked::Crash { running } })
}

pub fn prompt() -> Prompt {
    let line = |label: Label, tone: Tone| Line::new(language::string(label), tone);
    let lines = vec![
        line(Label::PromptCrashWorker, Tone::Plain),
        line(Label::PromptCrashScreen, Tone::Warn),
        line(Label::PromptCrashTold, Tone::Muted),
    ];
    let choices = vec![
        link::button(WORKER, Label::ButtonCrashWorker, true),
        link::button(SCREEN, Label::ButtonCrashScreen, true),
    ];
    Prompt { choices, ..prompts::base(language::text(Label::PromptTestCrash), "", lines) }
}

/// Crashes what `key` names, unless work started meanwhile.
pub fn answer(app: &App, key: Key) -> Option<Ask> {
    let refused = refusal(app);
    if refused.is_none() {
        if key == SCREEN {
            crash::on_purpose();
        }
        crash_worker(app);
    }
    refused
}

/// Panics on a worker as screens start for short work.
fn crash_worker(app: &App) {
    if let Err(error) = app.plat.spawn(Worker::Lane, Box::new(|| crash::on_purpose())) {
        app.state.log(Note::worker_not_started(Worker::Lane.as_str(), &error));
        app.refusals.because(Toast::NotStarted, error);
    }
}
