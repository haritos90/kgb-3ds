//! Prompts before an action, and what confirming does.

mod answer;
mod plain;
#[cfg(test)]
pub(super) mod tests;

use std::mem;
use std::sync::Arc;

use server::archive::Contents;
use server::config::registry::{Entry, Value};
use server::files::Weight;
use server::firm::patching::GamePatching;
use server::platform::Power;
use server::state::Note;
use server::state::Transfer;
use server::storage::{Change, Unpack};
use server::undo::Leaving;

use super::titles::uninstall::Sheet;
use super::titles::{Export, Launch, Restore};
use ui::Label;
use ui::model::{CONFIRM_KEY, Command, Focus, Key, Prompt};

use super::Flow;
use super::files::clash::Clash;
use super::files::counting::Counting;
use super::files::edit::{Changed, Entering, Unsaved};
use super::files::prompts::{self, Undone, Unweighed};
use super::home;
use super::nand;
use super::release::Release;
use super::restart::Restart;
use super::store::Sheet as StoreSheet;
use super::store::adding::Adding;
use super::system::Sweep;
use super::unlock::Unlock;
use super::when_done::Leave;
use crate::app::App;

pub enum Ask {
    Uninstall(Sheet),
    Launch(Launch),
    /// Whether game patching changes to `is_on`.
    GamePatching {
        is_on: bool,
        /// The reading the prompt opened from.
        expected: Box<GamePatching>,
    },
    /// The saved value waits for a restart, which it offers.
    GamePatchingDone {
        is_on: bool,
    },
    /// A title's icon or ExeFS files copied to the card.
    Export(Export),
    /// A backup written over a game's save.
    Restore(Restore),
    /// `weight` is the size known so far.
    Delete {
        paths: Vec<String>,
        folders: usize,
        weight: Weight,
        undone: Undone,
        /// What waits for the folders' weight.
        unweighed: Option<Unweighed>,
        /// HOME Menu icons whose games go; none until read.
        icons: Option<usize>,
    },
    /// A long delete: listed as a job, or on screen.
    DeleteLong {
        paths: Vec<String>,
        weight: Weight,
        undone: Undone,
    },
    /// `deletes_source` is the tick; `charge` the battery level when low.
    Install {
        paths: Vec<String>,
        deletes_source: bool,
        charge: Option<u8>,
        /// Names of the chosen items that are not packages.
        skipped: Vec<String>,
        /// A package older than the installed one, as a line.
        older: Option<String>,
        /// DSiWare and seeded packages, read while the question shows.
        counts: Counting,
    },
    /// `free` is the card's room once extracted; `how` the ticks.
    Extract {
        path: String,
        contents: Option<Contents>,
        free: Option<u64>,
        how: Unpack,
    },
    /// A folder or a file in `folder`.
    New {
        folder: String,
    },
    /// A paste whose names are taken: skip, replace, keep both.
    Clash(Clash),
    /// Says why `name` cannot be acted on.
    Blocked {
        name: String,
        why: prompts::Blocked,
    },
    /// As `Blocked`; Back opens `then`.
    BlockedThen {
        name: String,
        why: prompts::Blocked,
        then: Box<Ask>,
    },
    /// `title` names the job's kind; `deletes_part` warns of its download.
    CancelJob {
        id: u32,
        name: String,
        title: Label,
        deletes_part: bool,
    },
    /// Deletes kept download `id`, freeing `size` bytes.
    DeleteDownload {
        id: String,
        name: String,
        size: u64,
    },
    /// Deletes undo entry `id` forever; asked as a delete is.
    ForgetUndo {
        id: u32,
        paths: Vec<String>,
        folders: usize,
        weight: Weight,
        /// Console tickets the entry keeps, lost with it.
        tickets: usize,
    },
    /// A smaller undo space; `name` is empty when off.
    ShrinkUndo {
        entry: &'static Entry,
        value: Value,
        name: String,
        leaving: Leaving,
    },
    /// Cancels the update of the app, which has the screens.
    CancelUpdate,
    CancelAll,
    /// Stopping the server cuts `transfers` short.
    StopServer {
        transfers: usize,
    },
    /// Leaving while work runs: plan it, or stop the work.
    Hold {
        leave: Leave,
        jobs: Vec<Arc<Transfer>>,
        /// Jobs running or queued, as the list counts them.
        active: usize,
    },
    /// Plans `leave` for when every job ends.
    WhenDone(Leave),
    /// Edited settings restart the running server.
    Restart(Box<Restart>),
    Release(Release),
    Power(Power),
    Pending(u32),
    /// What a System sweep removes.
    Sweep(Sweep),
    /// Crashes a worker or the screen thread, to try both.
    TestCrash,
    /// Turns NAND access on; only Y does.
    EnableNand,
    /// Ends every browser's session.
    SignOutAll,
    /// A change inside the card's title data; Y goes on.
    ChangeTitleData(Change),
    /// A move or rename takes `icons` forwarders' games.
    BreakIcons {
        change: Change,
        icons: usize,
    },
    /// A NAND change waiting for its PIN or keys.
    Unlock(Unlock),
    /// Type a link, or the last links again.
    LinkFrom {
        last: Option<String>,
    },
    /// Adds an app store, step by step.
    AddStore(Adding),
    /// Fetches and installs these links.
    InstallLinks {
        links: Vec<String>,
    },
    /// Unsaved text: save it, drop it, or keep editing.
    SaveChanges(Unsaved),
    /// The file changed on the card since it was opened.
    ReplaceChanged(Changed),
    /// A file in NAND's memory, asked about before it opens.
    EditNand(Entering),
    /// Deletes a user music playlist; songs stay on card.
    DeletePlaylist {
        id: String,
        name: String,
        songs: usize,
    },
    /// The Store asks, before a run or during one.
    Store(Box<StoreSheet>),
}

impl Ask {
    /// What the list above shows as its target.
    pub fn focus(&self) -> Option<Focus> {
        match self {
            Ask::Uninstall(_)
            | Ask::Launch(_)
            | Ask::GamePatching { .. }
            | Ask::Export(_)
            | Ask::Restore(_)
            | Ask::Delete { .. }
            | Ask::DeleteLong { .. }
            | Ask::Install { .. }
            | Ask::Extract { .. }
            | Ask::EditNand(_)
            | Ask::DeletePlaylist { .. }
            | Ask::Blocked { .. } => Some(Focus::Item),
            Ask::New { .. } | Ask::Clash(_) => Some(Focus::List),
            _ => None,
        }
    }

    /// Whether its answer closes the app.
    pub fn is_closing(&self) -> bool {
        match self {
            Ask::Hold { .. } | Ask::Power(_) | Ask::GamePatchingDone { .. } => true,
            Ask::Launch(launch) => launch.is_closing(),
            _ => false,
        }
    }

    /// Reads a question's counts again; true when they moved.
    pub fn refresh(&mut self, app: &App) -> bool {
        match self {
            Ask::Restart(restart) => restart.refresh(app),
            Ask::Delete { paths, icons, .. } if icons.is_none() => {
                *icons = nand::icons_now(app, paths);
                icons.is_some()
            }
            Ask::Uninstall(sheet) => sheet.refresh(app),
            Ask::StopServer { transfers } => {
                let connected = home::connected(app);
                mem::replace(transfers, connected) != connected
            }
            _ => false,
        }
    }

    /// A short confirm leaves tick rows to A alone.
    pub fn short_confirm(&self) -> Option<Label> {
        match self {
            Ask::Uninstall(sheet) if sheet.game.as_ref().is_some_and(|game| !game.is_program) => {
                Some(Label::ControlRemove)
            }
            Ask::EnableNand => Some(Label::ControlEnable),
            Ask::ChangeTitleData(_) | Ask::BreakIcons { .. } | Ask::EditNand(_) => Some(Label::ControlContinue),
            Ask::Restart(restart) => Some(restart.short_confirm()),
            _ => None,
        }
    }

    /// The prompt as shown: Y takes A's place as confirm.
    #[optimize(size)]
    pub fn prompt(&self, is_busy: bool) -> Option<Prompt> {
        // The Titles tab's prompts build themselves.
        let mut prompt = match self {
            Ask::Uninstall(sheet) => sheet.prompt(),
            Ask::Launch(launch) => launch.prompt(),
            Ask::Export(export) => export.prompt(),
            Ask::Restore(restore) => restore.prompt(),
            Ask::Sweep(sweep) => sweep.prompt(),
            Ask::Store(sheet) => sheet.prompt(),
            Ask::AddStore(adding) => adding.prompt(),
            _ => plain::prompt(self, is_busy)?,
        };
        prompt.confirm =
            prompt.confirm.map(|own| Command { key: if own.key == Key::A { CONFIRM_KEY } else { own.key }, ..own });
        Some(prompt)
    }

    /// Flips tick row `row`, where the prompt has one.
    pub fn flip(&mut self, row: usize) {
        match self {
            Ask::Uninstall(sheet) => return sheet.flip(row),
            Ask::Export(export) => return export.flip(row),
            _ => {}
        }
        let tick = match (self, row) {
            (Ask::Install { deletes_source: remove, .. }, 0) => remove,
            (Ask::Extract { how, .. }, 0) => &mut how.is_into_folder,
            (Ask::Extract { how, .. }, 1) => &mut how.deletes_after,
            (Ask::Clash(clash), 0) => &mut clash.keeps_both,
            _ => return,
        };
        *tick = !*tick;
    }
}

/// Asks the system for `action`; the app closes for it.
fn power(app: &App, action: Power) {
    app.state.log_err(app.plat.power(action), Note::power_refused);
}

/// The hold prompt for `leave` while work would stop.
pub(super) fn held(app: &App, leave: Leave) -> Option<Ask> {
    let jobs: Vec<Arc<Transfer>> = app.state.transfers().into_iter().filter(|transfer| transfer.writes()).collect();
    (!jobs.is_empty()).then(|| Ask::Hold { leave, jobs, active: app.state.transfer_count() })
}

/// Power off and reboot wait while work runs.
pub(super) fn guard(app: &App, ask: Ask) -> Ask {
    let leave = match ask {
        Ask::Power(Power::Off) => Leave::PowerOff,
        Ask::Power(Power::Reboot) => Leave::Restart,
        other => return other,
    };
    held(app, leave).unwrap_or(ask)
}

/// Leaves now: closes the app, or asks for power.
pub(super) fn leave_now(app: &App, leave: Leave) -> Flow {
    match leave.power() {
        Some(action) => {
            power(app, action);
            Flow::Stay
        }
        None => Flow::Exit,
    }
}
