//! A NAND change waiting for its PIN or keys.

use server::config::PIN_DIGITS;
use server::paths;
use server::storage::protected::{self, Protected, Protection, TWL_SYSTEM_KEYS};
use server::storage::{Change, Storage};
use ui::Label;
use ui::model::{Bottom, Hint, Key, KeySequence, Line, PadKey, PinPad, SEQUENCE_KEYS, Tone};

use super::{Ask, Flow, Keys, Nav, nand};
use crate::app::App;
use crate::language;

/// Whether a NAND change may run now.
pub enum Gate {
    /// Unlocked, and no guarded path reached.
    Open(Change),
    Shut(Unlock),
}

impl Gate {
    /// The PIN, then a guard's keys; saves ask keys alone.
    pub fn of(app: &App, change: Change) -> Gate {
        let is_unlocked = app.state.is_nand_unlocked();
        let keys = match &change {
            // Keys let one save through; only the PIN unlocks.
            Change::SaveEdit { path, .. } => {
                sequence(app, &change).or_else(|| (!is_unlocked).then(|| saving(app, &change, path)).flatten())
            }
            _ if is_unlocked => sequence(app, &change),
            _ => None,
        };
        let step = match keys {
            Some(sequence) => Step::Sequence(sequence),
            None if is_unlocked => return Gate::Open(change),
            None => Step::Pin(PinPad::new(nand::line(&change), PIN_DIGITS)),
        };
        Gate::Shut(Unlock { change, step })
    }
}

/// A NAND change and what it waits for.
pub struct Unlock {
    change: Change,
    step: Step,
}

enum Step {
    Pin(PinPad),
    Sequence(KeySequence),
}

/// What a frame's input leaves of an unlock.
enum Unlocked {
    Waiting(Unlock),
    Cancelled,
    Done(Change),
}

impl Unlock {
    /// B cancels; the pad types, a sequence takes keys.
    fn input(mut self, app: &App, keys: &Keys) -> Unlocked {
        if keys.is_pressed(Key::B) {
            return Unlocked::Cancelled;
        }
        let is_through = match &mut self.step {
            Step::Pin(pad) => match pressed_cell(pad, keys) {
                Some(PadKey::Cancel) => return Unlocked::Cancelled,
                Some(cell) => pad.type_cell(cell).is_some_and(|pin| {
                    pad.is_wrong = !app.state.unlock_nand(&pin);
                    !pad.is_wrong
                }),
                None => false,
            },
            Step::Sequence(sequence) => {
                let pressed: Vec<Key> = SEQUENCE_KEYS.into_iter().filter(|key| keys.is_pressed(*key)).collect();
                sequence.press(&pressed);
                sequence.is_done()
            }
        };
        if !is_through {
            return Unlocked::Waiting(self);
        }
        // Unlocked by the PIN, a guarded path still wants keys.
        if matches!(self.step, Step::Pin(_))
            && let Some(sequence) = sequence(app, &self.change)
        {
            self.step = Step::Sequence(sequence);
            return Unlocked::Waiting(self);
        }
        Unlocked::Done(self.change)
    }

    /// What A and B do, for the top screen's line.
    pub fn hints(&self) -> Vec<Hint> {
        let label = match self.step {
            Step::Pin(_) => Label::HintPress,
            Step::Sequence(_) => Label::HintSequence,
        };
        vec![
            Hint::fixed(&[Key::A], language::text(label)),
            Hint::fixed(&[Key::B], language::text(Label::ControlCancel)),
        ]
    }

    pub fn bottom(&self) -> Bottom {
        Bottom::Unlock(match &self.step {
            Step::Pin(pad) => ui::model::Unlock::Pin(pad.clone()),
            Step::Sequence(sequence) => ui::model::Unlock::Sequence(sequence.clone()),
        })
    }
}

/// The cell tapped, chosen with A, or by its key.
fn pressed_cell(pad: &mut PinPad, keys: &Keys) -> Option<PadKey> {
    let chosen = pad.choose(keys.row, (keys.side, keys.up_down), keys.is_pressed(Key::A));
    let named =
        || PadKey::ALL.into_iter().find(|cell| cell.button().is_some_and(|binding| keys.is_pressed(binding.key)));
    chosen.or_else(named)
}

/// The keys a guarded path in `change` needs.
fn sequence(app: &App, change: &Change) -> Option<KeySequence> {
    let found = protected::protection(change)?;
    let count = found.protection.keys();
    Some(KeySequence::new(nand::line(change), reason(change, &found), count, |bytes| app.plat.random(bytes)))
}

/// An unguarded save's keys: the fewest, its storage the reason.
fn saving(app: &App, change: &Change, path: &str) -> Option<KeySequence> {
    let reason = Line::new(language::text(Storage::of(path)?.label()), Tone::Warn);
    Some(KeySequence::new(nand::line(change), reason, TWL_SYSTEM_KEYS, |bytes| app.plat.random(bytes)))
}

/// Why the path matters; named when the change spans more.
fn reason(change: &Change, found: &Protected) -> Line {
    let (label, tone) = match found.protection {
        Protection::ConsoleUnique => (Label::ProtectionConsoleUnique, Tone::Bad),
        Protection::TitleDatabase => (Label::ProtectionTitleDatabase, Tone::Bad),
        Protection::TwlSystem => (Label::ProtectionTwlSystem, Tone::Warn),
    };
    let spans_more = match change {
        Change::Delete { paths, .. } | Change::Install { paths, .. } => paths.len() > 1,
        Change::Copy { sources, .. } | Change::Move { sources, .. } => sources.len() > 1,
        Change::Rename { .. }
        | Change::NewFolder { .. }
        | Change::NewFile { .. }
        | Change::SaveEdit { .. }
        | Change::Extract { .. } => false,
    };
    let why = language::text(label);
    let line =
        if spans_more { language::fill(Label::ProtectionNamed, &[paths::name(&found.path), why]) } else { why.into() };
    Line::new(line, tone)
}

impl Nav {
    /// Keys act on their press while unlocking.
    pub fn takes_presses(&self) -> bool {
        matches!(self.ask, Some(Ask::Unlock(_)))
    }

    /// Pad or sequence input; once through, the change runs.
    pub(super) fn unlock_input(&mut self, app: &App, keys: &Keys) -> Flow {
        match self.ask.take() {
            Some(Ask::Unlock(unlock)) => match unlock.input(app, keys) {
                Unlocked::Waiting(unlock) => self.ask = Some(Ask::Unlock(unlock)),
                Unlocked::Cancelled => {}
                Unlocked::Done(change) => self.files.confirmed(app, change),
            },
            other => self.ask = other,
        }
        Flow::Stay
    }
}
