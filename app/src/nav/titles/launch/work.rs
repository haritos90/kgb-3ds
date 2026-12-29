//! Background launch preparation, handover, rename and power finish.

use std::collections::HashMap;
use std::sync::Arc;

use server::ds::twilight::rename;
use server::ds::twilight::{self, Handover};
use server::emu::prefs::Prefs;
use server::failure::{Failure, Fault};
use server::loader::{self, Target, Unfit};
use server::paths;
use server::platform::{Fs, Media, Power};
use server::state::{Note, State as SharedState};
use server::title_id;
use server::titles::play_time::Played;
use server::titles::ready;
use server::toast::Toast;
use ui::model::Icon;
use ui::screens::NameRoom;

use super::{Ask, Launch, Start, asked_name, done, retro, with_titles};
use crate::app::App;
use crate::nav::Lane;
use crate::nav::files::prompts::Blocked;
use crate::platform::Platform;

/// Launch prompt work dispatched onto a background lane.
pub enum Prep {
    Homebrew { path: String, name: String, icon: Option<Icon> },
    DsGame { path: String, name: String, icon: Option<Icon> },
    RetroGame { path: String, name: String, icon: Option<Icon> },
}

/// Result of an off-thread launch preparation or confirmation.
pub enum Outcome {
    Ask(Ask),
    Renamed { ask: Option<Ask>, moves: Vec<(String, String)>, failed: Option<(String, Fault)> },
    Nothing,
}

/// Runs launch preparation and handover off the screen thread.
#[derive(Default)]
pub struct Launching(Lane<Outcome>);

/// What a DS game launch writes, or why it cannot.
#[inline(never)]
#[optimize(size)]
fn handover(sd: &dyn Fs, plat: &dyn Platform, path: &str) -> Result<Handover, Failure> {
    with_titles(plat, |titles| twilight::prepare(sd, titles, path))
}

/// Prepares a `.3dsx` launch prompt off-thread.
#[inline(never)]
#[optimize(size)]
fn prepare_homebrew(
    sd: &dyn Fs,
    plat: &dyn Platform,
    state: &SharedState,
    path: &str,
    name: String,
    icon: Option<Icon>,
) -> Ask {
    let start = Target::new(sd, path).and_then(|target| {
        let has_loader = plat.tell_homebrew_loader(&[]).is_ok();
        let is_homebrew = plat.runs_as_homebrew();
        let jump = with_titles(plat, |titles| loader::route(has_loader, is_homebrew, titles))?;
        Ok(Start::Homebrew { path: path.to_string(), target, jump })
    });
    match start {
        Ok(start) => Ask::Launch(Launch { name, start, icon, jobs: state.transfer_count() }),
        Err(unfit) => {
            if let Unfit::Broken(broken) = &unfit {
                state.log(broken.note(path));
            }
            Ask::Blocked { name: asked_name(&name, path, NameRoom::Heading), why: Blocked::Launch(unfit) }
        }
    }
}

/// Asks to rename, launch, or says why not, off-thread.
#[optimize(size)]
fn ds_ask(sd: &dyn Fs, plat: &dyn Platform, state: &SharedState, path: &str, name: String, icon: Option<Icon>) -> Ask {
    let start = match handover(sd, plat, path) {
        Ok(_) => Ok(Start::DsGame { path: path.to_string() }),
        Err(Failure::GamePathUnwritable) => rename::plan(sd, path).map(|rename| Start::Rename { rename }),
        Err(failure) => Err(failure),
    };
    match start {
        Ok(start) => Ask::Launch(Launch { name, start, icon, jobs: state.transfer_count() }),
        Err(failure) => {
            let name = asked_name(&name, path, NameRoom::Heading);
            Ask::Blocked { name, why: Blocked::Launch(Unfit::Failure(failure)) }
        }
    }
}

/// Writes TWiLight Menu++'s keys and requests power off-thread.
#[inline(never)]
#[optimize(size)]
fn prepare_ds_start(sd: &dyn Fs, plat: &dyn Platform, state: &SharedState, path: &str) -> Outcome {
    // The file may have changed while the question was open.
    match handover(sd, plat, path) {
        Ok(handover) => match handover.write(sd) {
            Ok(()) => match plat.power(handover.power) {
                Ok(()) => state.log(Note::homebrew_launched(path)),
                Err(error) => {
                    state.log(Note::homebrew_launch_failed(path, &error));
                    if let Some(note) = twilight::put_back(sd) {
                        state.log(note);
                    }
                }
            },
            Err(error) => {
                state.log(Note::homebrew_launch_failed(path, &error));
                if let Some(note) = twilight::put_back(sd) {
                    state.log(note);
                }
            }
        },
        Err(failure) => state.log(Note::homebrew_launch_failed(path, failure)),
    }
    Outcome::Nothing
}

/// Asks for the jump to an installed title off-thread.
#[inline(never)]
#[optimize(size)]
fn start_title(sd: &dyn Fs, plat: &dyn Platform, state: &SharedState, id: u64, media: Media) -> Result<(), Fault> {
    // It may have been removed while the question was open.
    plat.listing().check(id, media)?;
    ready::check(id, sd)?;
    retro::settle(sd, plat, state);
    plat.power(Power::Launch(id, media)).map_err(|error| Fault::of_io(&error))?;
    state.log(Note::title_launched(&title_id::hex(id).to_string()));
    Ok(())
}

/// Checks `.3dsx`, notifies `hb:ldr`, and requests power off-thread.
#[inline(never)]
#[optimize(size)]
fn prepare_homebrew_start(
    sd: &dyn Fs,
    plat: &dyn Platform,
    state: &SharedState,
    path: &str,
    target: &Target,
    jump: Power,
) -> Outcome {
    // The file may have changed while the question was open.
    if let Err(unfit) = loader::check_program(sd, path) {
        state.log(match unfit {
            Unfit::Broken(broken) => broken.note(path),
            Unfit::Failure(failure) => Note::homebrew_launch_failed(path, failure),
        });
        return Outcome::Nothing;
    }
    if let Err(error) = plat.tell_homebrew_loader(&[target.file(), target.arguments()]) {
        state.log(Note::homebrew_launch_failed(path, &error));
        return Outcome::Nothing;
    }
    match plat.power(jump) {
        Ok(()) => state.log(Note::homebrew_launched(path)),
        Err(error) => {
            state.log(Note::homebrew_launch_failed(path, &error));
            let forgotten = plat.tell_homebrew_loader(&[loader::FORGET]);
            state.log_err(forgotten, |fault| Note::homebrew_launch_failed(path, fault));
        }
    }
    Outcome::Nothing
}

/// Renames a DS game and its side files off-thread.
#[inline(never)]
#[optimize(size)]
fn apply_rename(sd: &dyn Fs, plat: &dyn Platform, state: &SharedState, launch: Launch) -> Outcome {
    let Start::Rename { rename } = launch.start else { return Outcome::Nothing };
    // The card may have changed while the question was open.
    let (from, _) = rename.game();
    let fresh = ds_ask(sd, plat, state, from, launch.name.clone(), launch.icon.clone());
    if !matches!(&fresh, Ask::Launch(Launch { start: Start::Rename { rename: now }, .. }) if *now == rename) {
        return Outcome::Renamed { ask: Some(fresh), moves: Vec::new(), failed: None };
    }
    if let Err(stuck) = rename.apply(sd) {
        let fault = Fault::of_io(&stuck.error);
        return Outcome::Renamed { ask: None, moves: stuck.left, failed: Some((stuck.path, fault)) };
    }
    let (from, to) = rename.game();
    // Files names the game by its file; keep that.
    let name = if launch.name == paths::name(from) { paths::name(to).to_string() } else { launch.name };
    let ask = ds_ask(sd, plat, state, to, name, launch.icon);
    Outcome::Renamed { ask: Some(ask), moves: rename.moves, failed: None }
}

impl Prep {
    #[inline(never)]
    #[optimize(size)]
    fn run(self, sd: &dyn Fs, plat: &dyn Platform, state: &SharedState, prefs: &Prefs) -> Outcome {
        let ask = match self {
            Prep::Homebrew { path, name, icon } => prepare_homebrew(sd, plat, state, &path, name, icon),
            Prep::DsGame { path, name, icon } => ds_ask(sd, plat, state, &path, name, icon),
            Prep::RetroGame { path, name, icon } => retro::prepare_game(sd, plat, state, prefs, &path, name, icon),
        };
        Outcome::Ask(ask)
    }
}

impl Launching {
    /// Starts preparing a launch prompt off the screen thread.
    pub fn prepare(&self, app: &App, prep: Prep) -> Option<Outcome> {
        if self.0.is_free() {
            let (sd, plat, state, prefs) =
                (app.sd.clone(), app.plat.clone(), app.state.clone(), app.emu_prefs.current());
            if !self.0.start(app, move || prep.run(sd.as_ref(), plat.as_ref(), &state, &prefs)) {
                app.refusals.because(Toast::NotStarted, Failure::NoThread);
            }
        }
        self.0.take()
    }

    /// Starts confirming a launch off the screen thread.
    pub fn confirm(&self, app: &App, launch: Launch, plays: Option<Arc<HashMap<u64, Played>>>) -> Option<Outcome> {
        self.0.take();
        if !self.0.is_free() {
            app.refusals.because(Toast::NotStarted, Failure::AlreadyRunning);
            return None;
        }
        let (sd, plat, state, jumps) = (app.sd.clone(), app.plat.clone(), app.state.clone(), app.noted_jumps.clone());
        let (refusals, prefs) = (app.refusals.clone(), app.emu_prefs.current());
        let started = self.0.start(app, move || match launch.start {
            Start::Title(id, media) => {
                if let Err(fault) = start_title(sd.as_ref(), plat.as_ref(), &state, id, media) {
                    refusals.because(Toast::NotStarted, fault);
                }
                Outcome::Nothing
            }
            Start::Menu { core, jump } => retro::start_alone(sd.as_ref(), plat.as_ref(), &state, core, jump),
            Start::Homebrew { path, target, jump } => {
                prepare_homebrew_start(sd.as_ref(), plat.as_ref(), &state, &path, &target, jump)
            }
            Start::DsGame { path } => prepare_ds_start(sd.as_ref(), plat.as_ref(), &state, &path),
            Start::Rename { .. } => apply_rename(sd.as_ref(), plat.as_ref(), &state, launch),
            Start::Core { path, .. } => {
                retro::start(sd.as_ref(), plat.as_ref(), &state, &jumps, plays.as_deref(), &prefs, &path)
            }
        });
        if !started {
            app.refusals.because(Toast::NotStarted, Failure::NoThread);
        }
        self.0.take()
    }

    /// Harvests a completed background launch outcome.
    pub fn take(&self) -> Option<Outcome> {
        self.0.take()
    }

    /// Whether no launch work is running or waiting.
    pub fn is_free(&self) -> bool {
        self.0.is_free()
    }
}

/// Applies a finished launch outcome on the screen thread.
pub fn finish(app: &App, outcome: Outcome) -> (Option<Ask>, bool) {
    match outcome {
        Outcome::Ask(ask) => (Some(ask), false),
        Outcome::Renamed { ask, moves, failed } => {
            if let Some((path, fault)) = failed {
                app.refusals.because(Toast::NotRenamed, fault.failure);
                app.state.log(Note::rename_failed(&path, fault));
            }
            done(app, moves);
            (ask, true)
        }
        Outcome::Nothing => (None, false),
    }
}
