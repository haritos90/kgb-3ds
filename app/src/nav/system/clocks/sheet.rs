//! The Clocks prompts and the offset editor.

use server::clock::{self, Action, Field, OffsetFields, Plan, Reading};
use server::time::TimeFormat;
use ui::Label;
use ui::model::{Fact, Key, Sheet, SheetButton, SheetField, Tone};

use crate::language;
use crate::nav::{Control, Keys};

/// Which prompt is open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SheetKind {
    System,
    Hardware,
    Sync,
    Offset,
}

impl SheetKind {
    pub fn needs_network(self) -> bool {
        matches!(self, SheetKind::System | SheetKind::Hardware)
    }
}

/// An open prompt; the editor's fields when it edits.
pub struct Open {
    pub kind: SheetKind,
    fields: OffsetFields,
    field: usize,
}

/// What a key in a prompt asks for.
pub enum Answer {
    Stay,
    Close,
    Act(Action),
}

/// The clocks as a prompt shows them.
pub struct Moment {
    pub now: Reading,
    /// Local network time, when checked.
    pub network: Option<i64>,
    pub time_format: TimeFormat,
}

impl Moment {
    fn time(&self, milliseconds: i64) -> String {
        clock::time_of_day(milliseconds, self.time_format, language::current())
    }

    fn change(&self, from: i64, to: i64) -> String {
        language::fill(Label::ClocksChange, &[&self.time(from), &self.time(to)])
    }

    fn plan(&self, action: Action) -> Option<Plan> {
        clock::plan(action, self.now, self.network)
    }
}

fn fact(label: Label, value: String) -> Fact {
    Fact { label: language::string(label), value, tone: Tone::Plain, mark: None }
}

fn button(key: Key, label: Label, note: String, is_primary: bool) -> SheetButton {
    SheetButton { key, label: language::string(label), note, is_primary }
}

fn go_back() -> SheetButton {
    button(Key::B, Label::ButtonGoBack, String::new(), false)
}

/// What one of the two set prompts names and changes.
struct SetPrompt {
    kind: SheetKind,
    title: Label,
    /// The clock that takes network time, and its label.
    clock: Label,
    changes: fn(Reading) -> i64,
    action: Action,
}

const SET_PROMPTS: [SetPrompt; 2] = [
    SetPrompt {
        kind: SheetKind::System,
        title: Label::ClocksSetSystemTitle,
        clock: Label::FactSystemTime,
        changes: |clocks| clocks.system,
        action: Action::SystemKeepHardware,
    },
    SetPrompt {
        kind: SheetKind::Hardware,
        title: Label::ClocksSetHardwareTitle,
        clock: Label::FactHardwareClock,
        changes: |clocks| clocks.hardware,
        action: Action::HardwareKeepSystem,
    },
];

fn sheet(title: Label, rows: Vec<Fact>, buttons: Vec<Vec<SheetButton>>) -> Sheet {
    Sheet { title: language::string(title), fields: Vec::new(), field: 0, rows, buttons }
}

/// B and A under a change.
fn confirm_buttons() -> Vec<Vec<SheetButton>> {
    vec![vec![go_back(), button(Key::Y, Label::ButtonSet, String::new(), true)]]
}

/// A set prompt: the clock before and after.
fn set_sheet(prompt: &SetPrompt, at: &Moment) -> Option<Sheet> {
    at.plan(prompt.action)?;
    let change = fact(prompt.clock, at.change((prompt.changes)(at.now), at.network?));
    Some(sheet(prompt.title, vec![change], confirm_buttons()))
}

impl Open {
    /// The editor starts from the offset in effect.
    pub fn new(kind: SheetKind, offset: i64) -> Open {
        Open { kind, fields: OffsetFields::of(offset), field: 1 }
    }

    fn set_prompt(&self) -> Option<&'static SetPrompt> {
        SET_PROMPTS.iter().find(|prompt| prompt.kind == self.kind)
    }

    /// What B does in this prompt.
    pub fn controls() -> Vec<Control> {
        vec![Control::named(&[Key::B], Label::ButtonGoBack)]
    }

    /// Takes the keys and taps of one frame.
    pub fn input(&mut self, keys: &Keys) -> Answer {
        if keys.is_pressed(Key::B) {
            return Answer::Close;
        }
        // Y confirms; X is the Sync sheet's second choice.
        let (yes, other) = (keys.is_pressed(Key::Y), keys.is_pressed(Key::X));
        match (self.kind, self.set_prompt()) {
            (_, Some(prompt)) if yes => Answer::Act(prompt.action),
            (SheetKind::Sync, _) if yes => Answer::Act(Action::SyncToSystem),
            (SheetKind::Sync, _) if other => Answer::Act(Action::SyncToHardware),
            (SheetKind::Offset, _) if yes => Answer::Act(Action::Offset(self.fields.to_ms())),
            (SheetKind::Offset, _) => {
                self.edit(keys);
                Answer::Stay
            }
            _ => Answer::Stay,
        }
    }

    /// Left and Right pick a field; Up and Down step.
    fn edit(&mut self, keys: &Keys) {
        let last = Field::ALL.len() - 1;
        self.field = (self.field as i32 + keys.side).clamp(0, last as i32) as usize;
        if let Some(i) = keys.row {
            self.field = i.min(last);
        }
        let mut by = -keys.up_down;
        if let Some(step) = keys.step {
            self.field = step.at.min(last);
            by += step.by;
        }
        if by != 0 {
            self.fields = self.fields.step(Field::at(self.field), by);
        }
    }

    /// The prompt as drawn now; none without what it needs.
    pub fn sheet(&self, at: &Moment) -> Option<Sheet> {
        let now = at.now;
        match self.kind {
            SheetKind::System | SheetKind::Hardware => set_sheet(self.set_prompt()?, at),
            SheetKind::Sync => {
                let rows = vec![
                    fact(Label::FactSystemTime, at.time(now.system)),
                    fact(Label::FactHardwareClock, at.time(now.hardware)),
                ];
                let choices = vec![
                    button(Key::X, Label::ClocksToHardware, String::new(), false),
                    button(Key::Y, Label::ClocksToSystem, String::new(), true),
                ];
                Some(sheet(Label::ClocksSyncTitle, rows, vec![choices, vec![go_back()]]))
            }
            SheetKind::Offset => {
                let rows = vec![fact(Label::FactSystemTime, at.change(now.system, now.hardware + self.fields.to_ms()))];
                let editor = sheet(Label::ClocksOffsetTitle, rows, confirm_buttons());
                Some(Sheet { fields: self.fields(), field: self.field, ..editor })
            }
        }
    }

    fn fields(&self) -> Vec<SheetField> {
        let units =
            [None, Some(Label::ClocksUnitHours), Some(Label::ClocksUnitMinutes), Some(Label::ClocksUnitSeconds)];
        let field = |(field, unit): (Field, Option<Label>)| SheetField {
            value: self.fields.text(field),
            unit: unit.map_or_else(String::new, language::string),
        };
        Field::ALL.into_iter().zip(units).map(field).collect()
    }
}
