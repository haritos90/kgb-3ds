//! What follows once every Activity ends; prompts and countdown.

use std::time::Instant;

pub use server::state::Leave;
use server::state::State;
use ui::Label;
use ui::model::controls::activity;
use ui::model::{
    BottomScreen, Command, Key, Line, Notice, Picker, Place, Progress, Prompt, Status, Tab, Tone, Top, TopScreen,
    WhenDone,
};

use super::control::Control;
use super::system::pick::{self, Picked};
use super::{Ask, Effect, Keys};
use crate::language;
use crate::period::COUNTDOWN;
use crate::update;

const MILLIS_PER_SECOND: u128 = 1000;

/// A value of the When done list.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Value {
    Nothing,
    /// Restart the server into the settings that wait.
    RestartServer,
    Leave(Leave),
}

const EXIT: Value = Value::Leave(Leave::Exit);
const RESTART: Value = Value::Leave(Leave::Restart);
const POWER_OFF: Value = Value::Leave(Leave::PowerOff);
/// The list's values: Nothing, then each way to leave.
const VALUES: [Value; 4] = [Value::Nothing, EXIT, RESTART, POWER_OFF];
/// The list while a server restart waits for the Activities.
const SERVING: [Value; 5] = [Value::Nothing, Value::RestartServer, EXIT, RESTART, POWER_OFF];

impl Value {
    fn label(self) -> Label {
        match self {
            Value::Nothing => Label::WhenDoneNothing,
            Value::RestartServer => Label::WhenDoneServer,
            Value::Leave(leave) => leave.value(),
        }
    }

    /// The word the narrow Activity control shows.
    fn short(self) -> Label {
        if self == Value::RestartServer { Label::WhenDoneControlServer } else { self.label() }
    }

    fn effect(self) -> Label {
        match self {
            Value::Nothing => Label::WhenDoneEffectNothing,
            Value::RestartServer => Label::WhenDoneEffectServer,
            Value::Leave(leave) => leave.effect(),
        }
    }
}

/// The values listed; a waiting server restart adds its own.
fn values(restarts: bool) -> &'static [Value] {
    if restarts { &SERVING } else { &VALUES }
}

/// What each way to leave reads as on the screens.
pub trait Words {
    fn value(self) -> Label;
    fn effect(self) -> Label;
    fn note(self) -> Label;
    fn asked(self) -> Label;
    fn planned(self) -> Label;
    fn held(self) -> Label;
    fn cut(self) -> Label;
    fn after(self) -> Label;
    fn now(self) -> Label;
    fn countdown(self) -> Option<(Label, Label)>;
}

impl Words for Leave {
    fn value(self) -> Label {
        match self {
            Leave::Exit => Label::WhenDoneExit,
            Leave::Restart => Label::WhenDoneRestart,
            Leave::PowerOff => Label::WhenDonePowerOff,
        }
    }

    fn effect(self) -> Label {
        match self {
            Leave::Exit => Label::WhenDoneEffectExit,
            Leave::Restart => Label::WhenDoneEffectRestart,
            Leave::PowerOff => Label::WhenDoneEffectPowerOff,
        }
    }

    /// The Activity header's note while planned.
    fn note(self) -> Label {
        match self {
            Leave::Exit => Label::WhenDoneNoteExit,
            Leave::Restart => Label::WhenDoneNoteRestart,
            Leave::PowerOff => Label::WhenDoneNotePowerOff,
        }
    }

    fn asked(self) -> Label {
        match self {
            Leave::Exit => Label::PromptWhenExit,
            Leave::Restart => Label::PromptWhenRestart,
            Leave::PowerOff => Label::PromptWhenPowerOff,
        }
    }

    /// The note once planned.
    fn planned(self) -> Label {
        match self {
            Leave::Exit => Label::WhenDonePlannedExit,
            Leave::Restart => Label::WhenDonePlannedRestart,
            Leave::PowerOff => Label::WhenDonePlannedPowerOff,
        }
    }

    fn held(self) -> Label {
        match self {
            Leave::Exit => Label::PromptHoldExit,
            Leave::Restart => Label::PromptHoldRestart,
            Leave::PowerOff => Label::PromptHoldPowerOff,
        }
    }

    /// What leaving now does to the Activities.
    fn cut(self) -> Label {
        match self {
            Leave::Exit => Label::PromptCutExit,
            Leave::Restart => Label::PromptCutRestart,
            Leave::PowerOff => Label::PromptCutPowerOff,
        }
    }

    fn after(self) -> Label {
        match self {
            Leave::Exit => Label::ButtonExitAfter,
            Leave::Restart => Label::ButtonRestartAfter,
            Leave::PowerOff => Label::ButtonPowerOffAfter,
        }
    }

    fn now(self) -> Label {
        match self {
            Leave::Exit => Label::ButtonExitNow,
            Leave::Restart => Label::ButtonRestartNow,
            Leave::PowerOff => Label::ButtonPowerOffNow,
        }
    }

    /// The countdown's title and its at-once button; exiting needs none.
    fn countdown(self) -> Option<(Label, Label)> {
        match self {
            Leave::Exit => None,
            Leave::Restart => Some((Label::WhenDoneRestarting, Label::ButtonRestartAtOnce)),
            Leave::PowerOff => Some((Label::WhenDonePoweringOff, Label::ButtonPowerOffAtOnce)),
        }
    }
}

/// The open list: the pad, its values, the one set.
struct Choosing {
    place: Place,
    values: &'static [Value],
    selected: Option<usize>,
}

/// The plan, the open list, when the last Activity ended.
#[derive(Default)]
pub struct Plan {
    leave: Option<Leave>,
    choosing: Option<Choosing>,
    since: Option<Instant>,
    /// The shared plan's stamp last followed.
    seen: u32,
    /// The shared plan holds this one's last change.
    is_shared: bool,
}

impl Plan {
    pub fn set(&mut self, leave: Option<Leave>) {
        self.leave = leave;
        self.since = None;
        self.is_shared = false;
    }

    /// Shares a change made here, else takes the page's.
    pub fn follow(&mut self, state: &State) {
        if !self.is_shared {
            state.plan_when_done(self.leave);
            self.is_shared = true;
        } else if state.when_done_stamp() != self.seen {
            self.leave = state.when_done();
            self.since = None;
        }
        self.seen = state.when_done_stamp();
    }

    /// What follows: the planned leave, else a waiting restart.
    fn value(&self, restarts: bool) -> Value {
        match self.leave {
            Some(leave) => Value::Leave(leave),
            None if restarts => Value::RestartServer,
            None => Value::Nothing,
        }
    }

    /// The Activity control: dimmed without Activities, warning once set.
    pub fn control(&self, is_usable: bool, restarts: bool) -> WhenDone {
        let value = self.value(restarts);
        WhenDone { value: language::string(value.short()), is_set: value != Value::Nothing, is_enabled: is_usable }
    }

    /// Such as "Power off when done"; empty with nothing planned.
    pub fn note(&self, restarts: bool) -> String {
        match self.value(restarts) {
            Value::Nothing => String::new(),
            Value::RestartServer => language::string(Label::WhenDoneNoteServer),
            Value::Leave(leave) => language::string(leave.note()),
        }
    }

    pub fn picker(&self) -> Option<Picker> {
        let Choosing { place, values, selected } = self.choosing.as_ref()?;
        Some(Picker {
            title: language::string(Label::WhenDoneTitle),
            options: values.iter().map(|value| language::string(value.label())).collect(),
            selected: *selected,
            default: Some(0),
            cursor: place.cursor(),
            offset: place.offset(),
            samples: Vec::new(),
        })
    }

    /// The value under the pad and its effect, while choosing.
    pub fn card(&self) -> Option<Top> {
        let Choosing { place, values, .. } = self.choosing.as_ref()?;
        let value = values.get(place.cursor()).copied().unwrap_or(Value::Nothing);
        let lines = vec![Line::new(language::string(value.effect()), Tone::Muted)];
        Some(Top::Notice(Notice {
            title: language::string(value.label()),
            lines,
            progress: None,
            actions: Vec::new(),
            pressed: None,
        }))
    }

    /// The top screen's keys on the Activity tab.
    pub fn controls(&self, is_usable: bool) -> Vec<Control> {
        match (&self.choosing, is_usable) {
            (Some(_), _) => pick::CONTROLS.to_vec(),
            (None, true) => vec![Control::bound(&activity::WHEN_DONE)],
            (None, false) => Vec::new(),
        }
    }

    /// SELECT opens the list; while open it takes every key.
    pub fn input(&mut self, keys: &Keys, is_usable: bool, restarts: bool) -> Option<Effect> {
        let Some(mut choosing) = self.choosing.take() else {
            if !is_usable || !keys.is_pressed(activity::WHEN_DONE.key) {
                return None;
            }
            let values = values(restarts);
            let selected = values.iter().position(|value| *value == self.value(restarts));
            self.choosing = Some(Choosing { place: pick::open(selected.unwrap_or(0), values.len()), values, selected });
            return Some(Effect::None);
        };
        match pick::input(&mut choosing.place, keys, choosing.values.len()) {
            Picked::Stay => self.choosing = Some(choosing),
            Picked::Close => {}
            Picked::Chosen(i) => match choosing.values.get(i).copied() {
                // Nothing follows: a waiting restart goes too.
                Some(Value::Nothing) | None => {
                    self.set(None);
                    return Some(if restarts { Effect::DropRestart } else { Effect::None });
                }
                Some(Value::RestartServer) => self.set(None),
                Some(Value::Leave(leave)) if Some(leave) == self.leave => {}
                Some(Value::Leave(leave)) => return Some(Effect::Ask(Ask::WhenDone(leave))),
            },
        }
        Some(Effect::None)
    }

    /// Each frame: the planned leave, once no Activity is left.
    pub fn due(&mut self, activities: impl FnOnce() -> usize) -> Option<Leave> {
        let leave = self.leave?;
        if activities() > 0 {
            self.since = None;
            return None;
        }
        let since = *self.since.get_or_insert_with(Instant::now);
        let is_due = leave.countdown().is_none() || since.elapsed() >= COUNTDOWN;
        is_due.then(|| {
            self.set(None);
            leave
        })
    }

    /// Keeps the planned leave waiting, its countdown not begun.
    pub fn hold(&mut self) -> Option<Leave> {
        self.since = None;
        self.leave
    }

    /// The leave counting down, and the milliseconds left.
    pub fn counting(&self) -> Option<(Leave, u128)> {
        let (leave, since) = (self.leave?, self.since?);
        leave.countdown()?;
        Some((leave, COUNTDOWN.saturating_sub(since.elapsed()).as_millis()))
    }

    /// B drops the plan; Y leaves at once.
    pub fn countdown_input(&mut self, keys: &Keys) -> Option<Leave> {
        let (leave, _) = self.counting()?;
        if keys.is_pressed(Key::B) {
            self.set(None);
        }
        keys.is_pressed(Key::Y).then(|| {
            self.set(None);
            leave
        })
    }
}

/// The countdown on both screens, `left` milliseconds before `leave`.
pub fn countdown((leave, left): (Leave, u128), status: Status, tab: Tab) -> Option<(TopScreen, BottomScreen)> {
    let (title, at_once) = leave.countdown()?;
    let whole = COUNTDOWN.as_millis();
    let seconds = left.div_ceil(MILLIS_PER_SECOND).to_string();
    let actions = vec![
        Command::new(Key::B, language::string(Label::ControlCancel)),
        Command::new(Key::Y, language::string(at_once)),
    ];
    let notice = Notice {
        title: language::fill(title, &[&seconds]),
        lines: vec![Line::new(language::string(Label::WhenDoneEnded), Tone::Muted)],
        progress: Some(Progress { done: (whole - left.min(whole)) as u64, total: whole as u64 }),
        actions,
        pressed: None,
    };
    Some(update::both(notice, status, tab))
}

/// Asks before planning `leave`: its effect, where it shows.
pub fn confirm(leave: Leave) -> Prompt {
    Prompt {
        title: language::string(leave.asked()),
        title_warning: None,
        subtitle: String::new(),
        name: String::new(),
        lines: vec![Line::new(language::string(leave.effect()), Tone::Plain)],
        cancel: Command::new(Key::B, language::string(Label::ButtonCancel)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: Some(Command::new(Key::Y, language::string(Label::ButtonConfirm))),
        is_dangerous: false,
        hint: language::string(Label::PromptPlanned),
    }
}

/// Why `leave` waits for `active` Activities, and the ways on.
pub fn hold(leave: Leave, active: usize) -> Prompt {
    let mut lines =
        [Label::PromptHoldRunning, leave.cut()].map(|line| Line::new(language::string(line), Tone::Plain)).to_vec();
    lines.push(Line::new(language::fill(Label::PromptHoldActive, &[&language::count(active as u64)]), Tone::Muted));
    Prompt {
        title: language::string(leave.held()),
        title_warning: None,
        subtitle: String::new(),
        name: String::new(),
        lines,
        cancel: Command::new(Key::B, language::string(Label::ButtonBack)),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: Some(Command::new(Key::X, language::string(leave.now()))),
        icon: None,
        confirm: Some(Command::new(Key::Y, language::string(leave.after()))),
        is_dangerous: false,
        hint: language::string(Label::PromptPlanned),
    }
}
