//! An older system's game, started by a RetroArch core title.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use server::card;
use server::emu::detect;
use server::emu::prefs::{LaunchTarget, Prefs, SystemOverride};
use server::emu::{self, ConsoleModel, InstallMode};
use server::failure::Failure;
use server::loader::Unfit;
use server::lock::LockExt;
use server::paths;
use server::platform::{Fs, Handoff, Media, Power, Title, Worker};
use server::retroarch::{self, Core, Launching, System};
use server::state::{Note, State};
use server::time;
use server::titles::play_time::{self, Played};
use server::titles::started::{self, Jump};
use ui::model::Icon;
use ui::screens::NameRoom;

use super::{Ask, Effect, Launch, Outcome, Prep, Start, asked_name, with_titles};
use crate::app::App;
use crate::language;
use crate::nav::files::prompts::Blocked;
use crate::nav::titles::launch_as::options::{emu_system_key, matching_wrapper, standalone_label};
use crate::platform::Platform;

/// Serialized background take-back queue and running state.
#[derive(Default)]
struct TakeBack {
    queue: Vec<Jump>,
    is_running: bool,
}

/// Clears `is_running` if a take-back worker unwinds or refuses.
struct Running(Option<Arc<Mutex<TakeBack>>>);

impl Running {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(taking) = self.0.take() {
            taking.locked().is_running = false;
        }
    }
}

/// Handoffs waiting to leave, paired with their noted jumps.
type KeptJumps = Arc<Mutex<Vec<(Arc<Handoff>, Jump)>>>;

/// Jumps noted in `plays-v1` whose power request still waits.
#[derive(Clone, Default)]
pub struct NotedJumps {
    kept: KeptJumps,
    taking: Arc<Mutex<TakeBack>>,
}

impl NotedJumps {
    /// Remembers `jump` until `handoff` runs or is dropped.
    pub fn keep(&self, handoff: Arc<Handoff>, jump: Jump) {
        self.kept.locked().push((handoff, jump));
    }

    fn remove_handoff(&self, handoff: &Arc<Handoff>) -> Option<Jump> {
        let mut kept = self.kept.locked();
        let at = kept.iter().position(|(held, _)| Arc::ptr_eq(held, handoff))?;
        Some(kept.swap_remove(at).1)
    }

    fn remove_jump(&self, action: &Power) -> Option<Jump> {
        let Power::LaunchWith(_, _, handoff) = action else { return None };
        self.remove_handoff(handoff)
    }

    /// Takes back the note of `action` synchronously before exit.
    pub fn take_back(&self, sd: &dyn Fs, state: &State, action: &Power) {
        let Some(jump) = self.remove_jump(action) else { return };
        started::take_back(sd, &jump).into_iter().for_each(|note| state.log(note));
    }

    /// Takes back the note of `action` off the screen thread.
    pub fn take_back_off_thread(&self, app: &App, action: &Power) {
        let Some(jump) = self.remove_jump(action) else { return };
        self.enqueue_take_back(app, jump);
    }

    /// Queues `jump` for serialized background take-back.
    pub fn enqueue_take_back(&self, app: &App, jump: Jump) {
        self.taking.locked().queue.push(jump);
        self.pump(app);
    }

    /// Starts one worker when queued jumps wait and none runs.
    pub fn pump(&self, app: &App) {
        {
            let mut taking = self.taking.locked();
            if taking.is_running || taking.queue.is_empty() {
                return;
            }
            taking.is_running = true;
        }
        let taking = self.taking.clone();
        let mut guard = Running(Some(self.taking.clone()));
        let (sd, state) = (app.sd.clone(), app.state.clone());
        let work = Box::new(move || {
            loop {
                let next = {
                    let mut held = taking.locked();
                    if held.queue.is_empty() {
                        held.is_running = false;
                        guard.disarm();
                        break;
                    }
                    held.queue.remove(0)
                };
                started::take_back(sd.as_ref(), &next).into_iter().for_each(|note| state.log(note));
            }
        });
        if let Err(error) = app.plat.spawn(Worker::Keep, work) {
            app.state.log(Note::worker_not_started(Worker::Keep.as_str(), &error));
        }
    }

    /// Drains any unstarted take-back jumps synchronously at shutdown.
    pub fn flush(&self, sd: &dyn Fs, state: &State) {
        loop {
            let next = {
                let mut taking = self.taking.locked();
                (!taking.queue.is_empty()).then(|| taking.queue.remove(0))
            };
            let Some(jump) = next else { break };
            started::take_back(sd, &jump).into_iter().for_each(|note| state.log(note));
        }
    }

    /// Whether a background take-back still runs or waits.
    pub fn is_settling(&self) -> bool {
        let taking = self.taking.locked();
        taking.is_running || !taking.queue.is_empty()
    }
}

/// Pure launch choice before SD ROM verification.
enum Chosen {
    Title(u64, Media),
    Core(Core, Media),
}

/// Verified launch target for an older system's game.
enum Resolved {
    Title(u64, Media),
    Core(Launching),
}

/// A core's start, or why it cannot be.
type Prepared = Result<Launching, Failure>;

#[optimize(size)]
fn core_installed(titles: &[Title], path: &str, key: &str) -> Option<(Core, Media)> {
    let core = Core::by_key(key).filter(|core| core.takes(path))?;
    let title = titles.iter().find(|title| core.is(title))?;
    Some((core, title.media.unwrap_or(Media::Sd)))
}

#[optimize(size)]
fn explicit_target(prefs: &Prefs, emu_key: &str, path: &str) -> Option<LaunchTarget> {
    if let Some(target) = prefs.game(path) {
        return Some(target.clone());
    }
    match prefs.system(emu_key) {
        SystemOverride::Concrete(target) => Some(target),
        SystemOverride::Auto | SystemOverride::Off => None,
    }
}

#[optimize(size)]
fn choose_target(titles: Option<&[Title]>, path: &str, prefs: &Prefs, model: ConsoleModel) -> Result<Chosen, Failure> {
    let system = System::of(path).ok_or(Failure::NotLaunchable)?;
    let titles = titles.ok_or(Failure::TitlesUnread)?;
    let emu_key = emu_system_key(system, path);
    if let Some(target) = explicit_target(prefs, emu_key, path) {
        return match &target {
            LaunchTarget::Standalone(emu) => {
                let found = detect::installed(titles, *emu).ok_or(Failure::CoreMissing)?;
                Ok(Chosen::Title(found.title_id, found.media))
            }
            LaunchTarget::HomeIcon { core }
            | LaunchTarget::SharedCoreIcon { core }
            | LaunchTarget::RomFolder { core } => {
                if matches!(target, LaunchTarget::HomeIcon { .. })
                    && let Some(wrapper) = matching_wrapper(titles, path)
                    && (core.is_none() || wrapper.core.as_deref() == core.as_deref())
                {
                    return Ok(Chosen::Title(wrapper.title_id, wrapper.media));
                }
                if let Some(key) = core.as_deref() {
                    let (core, media) = core_installed(titles, path, key).ok_or(Failure::CoreMissing)?;
                    return Ok(Chosen::Core(core, media));
                }
                if let Some(fallback) = emu::fallback_retroarch_core(emu_key, model)
                    && let Some((core, media)) = core_installed(titles, path, fallback)
                {
                    return Ok(Chosen::Core(core, media));
                }
                let (core, title) = system.installed(titles, path).ok_or(Failure::CoreMissing)?;
                Ok(Chosen::Core(core, title.media.unwrap_or(Media::Sd)))
            }
        };
    }
    if let Some(wrapper) = matching_wrapper(titles, path) {
        return Ok(Chosen::Title(wrapper.title_id, wrapper.media));
    }
    if let Some(plan) = prefs.resolve(emu_key, None, model)
        && let InstallMode::Standalone(emu) = plan.mode
        && let Some(found) = detect::installed(titles, emu)
    {
        return Ok(Chosen::Title(found.title_id, found.media));
    }
    let (core, title) = system.installed(titles, path).ok_or(Failure::CoreMissing)?;
    Ok(Chosen::Core(core, title.media.unwrap_or(Media::Sd)))
}

/// What starting `path` takes now, honoring live `emu_prefs`.
#[optimize(size)]
fn prepared(sd: &dyn Fs, plat: &dyn Platform, prefs: &Prefs, path: &str) -> Result<Resolved, Failure> {
    let model = ConsoleModel::from_is_new(plat.is_new_3ds());
    let chosen = with_titles(plat, |titles| choose_target(titles, path, prefs, model))?;
    if card::metadata(sd, path).map_err(|error| Failure::of_io(&error))?.is_none_or(|entry| entry.is_folder) {
        return Err(Failure::NotFound);
    }
    match chosen {
        Chosen::Title(id, media) => Ok(Resolved::Title(id, media)),
        Chosen::Core(core, media) => {
            let handoff = Arc::new(retroarch::handoff(path)?);
            Ok(Resolved::Core(Launching { core, power: Power::LaunchWith(core.title_id(), media, handoff) }))
        }
    }
}

/// The core `prepared` would start, alone; the path unchecked.
fn alone(plat: &dyn Platform, path: &str) -> Prepared {
    with_titles(plat, |titles| retroarch::prepare_menu(titles, path))
}

/// Why no core or chosen target can start `path`.
#[optimize(size)]
fn no_core(plat: &dyn Platform, prefs: Option<&Prefs>, system: System, path: &str) -> Blocked {
    if let Some(prefs) = prefs {
        let emu_key = emu_system_key(system, path);
        match explicit_target(prefs, emu_key, path) {
            Some(LaunchTarget::Standalone(emu)) => {
                return Blocked::Target(language::string(standalone_label(emu)));
            }
            Some(
                LaunchTarget::HomeIcon { core: Some(key) }
                | LaunchTarget::SharedCoreIcon { core: Some(key) }
                | LaunchTarget::RomFolder { core: Some(key) },
            ) => match Core::by_key(&key) {
                Some(core) if !core.takes(path) => {}
                Some(core) => return Blocked::Target(core.name.to_string()),
                None => return Blocked::Target(key),
            },
            _ => {}
        }
    }
    let core = system.taking(path);
    let is_served = plat.with_titles_now(|titles| system.is_served(titles)).unwrap_or(false);
    match system.ending(path).filter(|_| is_served) {
        Some(ending) => Blocked::Ending(system, ending, core),
        None => Blocked::Core(system, core),
    }
}

/// The question for `start`, or why game `path` cannot start.
fn asked(
    plat: &dyn Platform,
    state: &State,
    prefs: Option<&Prefs>,
    path: &str,
    start: Result<Start, Failure>,
    name: String,
    icon: Option<Icon>,
) -> Ask {
    match start {
        Ok(start) => Ask::Launch(Launch { name, start, icon, jobs: state.transfer_count() }),
        Err(failure) => {
            let why = match System::of(path) {
                Some(system) if failure == Failure::CoreMissing => no_core(plat, prefs, system, path),
                _ => Blocked::Launch(Unfit::Failure(failure)),
            };
            Ask::Blocked { name: asked_name(&name, path, NameRoom::Heading), why }
        }
    }
}

/// Prepares a RetroArch game launch prompt off the screen thread.
pub(super) fn prepare_game(
    sd: &dyn Fs,
    plat: &dyn Platform,
    state: &State,
    prefs: &Prefs,
    path: &str,
    name: String,
    icon: Option<Icon>,
) -> Ask {
    let start = prepared(sd, plat, prefs, path).map(|resolved| match resolved {
        Resolved::Title(id, media) => Start::Title(id, media),
        Resolved::Core(launching) => Start::Core { path: path.to_string(), core: launching.core },
    });
    asked(plat, state, Some(prefs), path, start, name, icon)
}

impl Launch {
    /// Schedules preparing a RetroArch game launch off-thread.
    pub fn retro_game(_app: &App, path: &str, name: String, icon: Option<Icon>) -> Effect {
        Effect::PrepareLaunch(Prep::RetroGame { path: path.to_string(), name, icon })
    }

    /// Asks to start game `path`'s core with no game.
    pub fn retroarch(app: &App, path: &str, name: String, icon: Option<Icon>) -> Effect {
        let start = alone(app.plat.as_ref(), path).map(|Launching { core, power }| Start::Menu { core, jump: power });
        Effect::Ask(asked(app.plat.as_ref(), &app.state, None, path, start, name, icon))
    }

    /// Like `retro_game`, for Files.
    pub fn retro_file(app: &App, path: &str) -> Effect {
        Launch::retro_game(app, path, paths::name(path).to_string(), None)
    }
}

/// Closes waiting jumps off-thread, logging any play-record notes.
pub(super) fn settle(sd: &dyn Fs, plat: &dyn Platform, state: &State) {
    // Back in KGB: a jump still waiting never started.
    let (_, closed) = started::settle(sd, |each| plat.play_history(each));
    closed.notes.into_iter().for_each(|note| state.log(note));
}

/// Starts `core` alone off-thread after settling waiting jumps.
pub(super) fn start_alone(sd: &dyn Fs, plat: &dyn Platform, state: &State, core: Core, jump: Power) -> Outcome {
    settle(sd, plat, state);
    if plat.power(jump).is_ok() {
        state.log(Note::title_launched(core.name));
    }
    Outcome::Nothing
}

/// Checks `path`, notes its jump, and requests power off-thread.
pub(super) fn start(
    sd: &dyn Fs,
    plat: &dyn Platform,
    state: &State,
    noted_jumps: &NotedJumps,
    plays: Option<&HashMap<u64, Played>>,
    prefs: &Prefs,
    path: &str,
) -> Outcome {
    // The card may have changed while the question was open.
    let launching = match prepared(sd, plat, prefs, path) {
        Ok(Resolved::Core(launching)) => launching,
        Ok(Resolved::Title(id, media)) => {
            if let Err(error) = plat.listing().check(id, media).and_then(|()| {
                settle(sd, plat, state);
                plat.power(Power::Launch(id, media)).map_err(|err| Failure::of_io(&err))
            }) {
                state.log(Note::homebrew_launch_failed(path, error));
            } else {
                state.log(Note::homebrew_launched(path));
            }
            return Outcome::Nothing;
        }
        Err(failure) => {
            state.log(Note::homebrew_launch_failed(path, failure));
            return Outcome::Nothing;
        }
    };
    let (core, at) = (launching.core.title_id(), play_time::minutes_of(time::now()));
    let launches = plays.map(|plays| plays.get(&core).map_or(0, |played| played.launches_in(at)));
    let jump = Jump { core, at, launches, path: path.to_string() };
    let notes = started::note(sd, jump.clone());
    notes.into_iter().for_each(|note| state.log(note));
    let handoff = match &launching.power {
        Power::LaunchWith(_, _, handoff) => Some(Arc::clone(handoff)),
        _ => None,
    };
    if let Some(handoff) = &handoff {
        noted_jumps.keep(Arc::clone(handoff), jump.clone());
    }
    match plat.power(launching.power) {
        Ok(()) => state.log(Note::homebrew_launched(path)),
        Err(error) => {
            if let Some(handoff) = &handoff {
                noted_jumps.remove_handoff(handoff);
            }
            state.log(Note::homebrew_launch_failed(path, &error));
            started::take_back(sd, &jump).into_iter().for_each(|note| state.log(note));
        }
    }
    Outcome::Nothing
}
