//! The screens that carry an app update across its restart.

use std::sync::Arc;
use std::time::Instant;

use server::card;
use server::platform::Fs;
use server::state::{Kind, Transfer, UpdateNote};
use server::storage::RESUME_FILE;
use server::version::Version;
use ui::Label;
use ui::model::{self, Bottom, BottomScreen, Command, Hint, Key, Line, Notice, Status, Tab, Tone, Top, TopScreen};

use crate::app::App;
use crate::language;
use crate::period::UPDATE_RESTART_PAUSE;
use crate::platform::UpdateStage;
use crate::whole;

/// The whole bar: installing 80%, restarting 10%, starting the rest.
const WHOLE: u64 = 1000;

/// Tabs as five-tab versions counted them; two are one now.
const FIVE_TABS: [Tab; 5] = [Tab::Home, Tab::Home, Tab::Titles, Tab::Files, Tab::System];

/// Reads and removes the note; none after a plain start.
pub fn take_note(sd: &dyn Fs) -> Option<UpdateNote> {
    let text = whole::note(sd, RESUME_FILE);
    // Unreadable, it goes too: no later start meets it.
    let _ = sd.remove_file(RESUME_FILE);
    text.map(|text| UpdateNote::parse(&text))
}

/// Leaves the note as the app closes to restart.
pub fn leave_note(sd: &dyn Fs, note: &UpdateNote) {
    // Nothing is left to show a failure.
    let _ = card::write_whole(sd, RESUME_FILE, note.text().as_bytes());
}

/// How a note names `tab`; older notes gave its place.
pub fn tab_name(tab: Tab) -> &'static str {
    match tab {
        Tab::Home => "home",
        Tab::Titles => "titles",
        Tab::Files => "files",
        Tab::Music => "music",
        Tab::Homebrew => "homebrew",
        Tab::Store => "store",
        Tab::System => "system",
    }
}

/// The tab `note` was left on; the first when unknown.
pub fn noted_tab(note: &UpdateNote) -> Tab {
    let named = Tab::ALL.into_iter().find(|tab| tab_name(*tab) == note.tab);
    let placed = || note.tab.parse().ok().and_then(|at: usize| FIVE_TABS.get(at).copied());
    named.or_else(placed).unwrap_or(Tab::Home)
}

/// The version the note says was replaced.
pub fn replaced(note: &UpdateNote) -> String {
    note.from.clone().unwrap_or_else(|| language::string(Label::UpdateEarlierVersion))
}

/// How far an update has come.
pub enum Phase {
    /// Bytes installed, in the package, and the versions.
    Installing { done: u64, total: u64, change: Option<String>, is_sent: bool },
    /// Milliseconds since the install finished, and the versions.
    Restarting(u64, Option<String>),
    /// The new version is loading.
    Starting,
}

/// Follows an update of the app across its restart.
#[derive(Default)]
pub struct Progress {
    /// When the update finished installing.
    restarting: Option<Instant>,
    /// The row that installed it, listed a moment longer.
    own: Option<u32>,
}

impl Progress {
    /// Whether work besides the update's own holds the restart.
    pub fn is_held(&self, app: &App) -> bool {
        app.state.with_transfers(|list| list.iter().any(|job| job.writes() && Some(job.id()) != self.own))
    }

    /// Where an update at `stage` stands, while on screen.
    pub fn phase(&mut self, app: &App, stage: UpdateStage) -> Option<Phase> {
        let to = app.state.update_target().map(|value| Version::of_title(value).to_string());
        let change = to.map(|to| format!("{} \u{2192} {to}", server::VERSION));
        match stage {
            UpdateStage::Updating => {
                let install = |list: &[Arc<Transfer>]| {
                    let job = list.iter().find(|transfer| transfer.job().kind == Kind::Install);
                    let counts = |transfer: &Arc<Transfer>| (transfer.done(), transfer.total());
                    let is_sent = job.is_some_and(|transfer| transfer.peer().is_some());
                    (job.map(|transfer| transfer.id()), job.map_or((0, 0), counts), is_sent)
                };
                let (own, (done, total), is_sent) = app.state.with_transfers(install);
                self.own = own;
                Some(Phase::Installing { done, total, change, is_sent })
            }
            UpdateStage::Updated => {
                let since = *self.restarting.get_or_insert_with(Instant::now);
                Some(Phase::Restarting(since.elapsed().as_millis() as u64, change))
            }
            UpdateStage::Idle => {
                self.restarting = None;
                None
            }
        }
    }
}

/// What an install is doing: taking bytes, or committing them.
fn installing(done: u64, total: u64, is_sent: bool) -> Label {
    match (total > 0 && done >= total, is_sent) {
        (true, _) => Label::UpdateFinishing,
        (false, true) => Label::UpdateReceiving,
        (false, false) => Label::UpdateInstalling,
    }
}

/// The notice while an update runs.
fn notice(phase: &Phase) -> Notice {
    let line = |text: String| Line::new(text, Tone::Muted);
    let (title, lines, done, action) = match phase {
        Phase::Installing { done, total, change, is_sent } => {
            let amounts = language::fill(Label::DeviceAmounts, &[&language::size(*done), &language::size(*total)]);
            let status = language::string(installing(*done, *total, *is_sent));
            let mut lines = Vec::with_capacity(3);
            if let Some(change) = change {
                lines.push(line(change.clone()));
            }
            lines.push(line(status));
            lines.push(line(amounts));
            let part = (done.min(total) * 800).checked_div(*total).unwrap_or(0);
            (
                language::string(Label::UpdateTitle),
                lines,
                part,
                Some(Command::new(Key::X, language::string(Label::ControlCancel))),
            )
        }
        Phase::Restarting(milliseconds, change) => {
            let restart = UPDATE_RESTART_PAUSE.as_millis() as u64;
            let part = 800 + milliseconds.min(&restart) * 100 / restart;
            let status = [Label::UpdateRestarting, Label::UpdateBackSoon].map(language::string);
            let lines = change.iter().cloned().chain(status).map(line).collect();
            (language::string(Label::UpdateTitle), lines, part, None)
        }
        Phase::Starting => {
            (language::string(Label::UpdateTitle), vec![line(language::string(Label::UpdateStarting))], 950, None)
        }
    };
    let actions = action.into_iter().collect();
    Notice { title, lines, progress: Some(model::Progress { done, total: WHOLE }), actions, pressed: None }
}

/// The notice on both screens; its general buttons become hints.
pub fn screens(phase: &Phase, status: Status, tab: Tab) -> (TopScreen, BottomScreen) {
    both(notice(phase), status, tab)
}

/// `notice` on both screens; its general buttons become hints.
pub fn both(notice: Notice, status: Status, tab: Tab) -> (TopScreen, BottomScreen) {
    let hints = notice
        .actions
        .iter()
        .filter(|own| own.key.is_general())
        .map(|own| Hint::new(vec![own.key], own.label.clone()))
        .collect();
    let top =
        TopScreen { status, body: Top::Notice(notice.clone()), hints, has_tabs: false, screenshot: None, held: None };
    (top, BottomScreen { tab, body: Bottom::Notice(notice), prompt: None, flow: None, held: None })
}

#[cfg(test)]
mod tests {
    use server::card::dirs;

    use super::*;
    use crate::tests::card;
    use crate::whole::FsExt;

    #[test]
    fn a_note_is_read_once_and_one_of_a_wrong_size_goes_unread() {
        let sd = card("update-note");
        sd.mkdirs(dirs::APP).unwrap();
        let note = UpdateNote::leaving(tab_name(Tab::Files), None);
        for (bytes, read) in [(note.text().into_bytes(), Some(Tab::Files)), (vec![b'1'; 0x2_0000], None)] {
            sd.write_all(RESUME_FILE, &bytes).unwrap();
            assert_eq!(take_note(sd.as_ref()).map(|note| noted_tab(&note)), read);
            assert!(sd.stat(RESUME_FILE).is_err(), "left for the next start");
        }
        assert!(take_note(sd.as_ref()).is_none());
    }
}
