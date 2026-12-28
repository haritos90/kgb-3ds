//! A NAND change waiting for the keys shown.

use std::time::Instant;

use server::paths;
use server::period::NAND_UNLOCK;
use server::storage::protected::{self, Protected, Protection, TWL_SYSTEM_KEYS};
use server::storage::{Change, Storage};
use ui::Label;
use ui::model::{Bottom, Hint, Key, KeySequence, Line, SEQUENCE_KEYS, Tone};
use ui::screens::NameRoom;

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
    /// Keys that unlock for a while, then a guard's own.
    pub fn of(app: &App, change: Change) -> Gate {
        let is_unlocked = app.state.is_nand_unlocked(Instant::now());
        let keys = match &change {
            // A save's keys let it through and unlock nothing.
            Change::SaveEdit { path, .. } => {
                sequence(app, &change).or_else(|| (!is_unlocked).then(|| saving(app, &change, path)).flatten())
            }
            _ if is_unlocked => sequence(app, &change),
            _ => None,
        };
        let (keys, is_lasting) = match keys {
            Some(keys) => (keys, false),
            None if is_unlocked => return Gate::Open(change),
            None => (unlocking(app, &change), true),
        };
        Gate::Shut(Unlock { change, keys, is_lasting })
    }
}

/// A NAND change and the keys it waits for.
pub struct Unlock {
    change: Change,
    keys: KeySequence,
    /// Whether they unlock the changes after it too.
    is_lasting: bool,
}

/// What a frame's input leaves of an unlock.
enum Unlocked {
    Waiting(Unlock),
    Cancelled,
    Done(Change),
}

impl Unlock {
    /// B cancels; every other key counts.
    fn input(mut self, app: &App, keys: &Keys) -> Unlocked {
        if keys.is_pressed(Key::B) {
            return Unlocked::Cancelled;
        }
        let pressed: Vec<Key> = SEQUENCE_KEYS.into_iter().filter(|key| keys.is_pressed(*key)).collect();
        self.keys.press(&pressed);
        if !self.keys.is_done() {
            return Unlocked::Waiting(self);
        }
        if self.is_lasting {
            app.state.unlock_nand(Instant::now());
            // Unlocked, a guarded path still wants its own keys.
            if let Some(keys) = sequence(app, &self.change) {
                (self.keys, self.is_lasting) = (keys, false);
                return Unlocked::Waiting(self);
            }
        }
        Unlocked::Done(self.change)
    }

    /// What A and B do, for the top screen's line.
    pub fn hints() -> Vec<Hint> {
        vec![
            Hint::fixed(&[Key::A], language::text(Label::HintSequence)),
            Hint::fixed(&[Key::B], language::text(Label::ControlCancel)),
        ]
    }

    pub fn bottom(&self) -> Bottom {
        Bottom::Unlock(self.keys.clone())
    }
}

/// The keys that unlock NAND changes: the fewest.
fn unlocking(app: &App, change: &Change) -> KeySequence {
    let minutes = NAND_UNLOCK.as_secs() / 60;
    let reason = Line::new(language::counted(Label::SequenceUnlocks, minutes as usize), Tone::Warn);
    KeySequence::new(nand::asked(change, NameRoom::Keys), reason, TWL_SYSTEM_KEYS, |bytes| app.plat.random(bytes))
}

/// The keys a guarded path in `change` needs.
fn sequence(app: &App, change: &Change) -> Option<KeySequence> {
    let found = protected::protection(change)?;
    let (asked, count) = (nand::asked(change, NameRoom::Keys), found.protection.keys());
    Some(KeySequence::new(asked, reason(change, &found), count, |bytes| app.plat.random(bytes)))
}

/// An unguarded save's keys: the fewest, its storage the reason.
fn saving(app: &App, change: &Change, path: &str) -> Option<KeySequence> {
    let reason = Line::new(language::text(Storage::of(path)?.label()), Tone::Warn);
    Some(KeySequence::new(nand::asked(change, NameRoom::Keys), reason, TWL_SYSTEM_KEYS, |bytes| app.plat.random(bytes)))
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
    /// Locks NAND and closes an open keys prompt unanswered.
    pub fn woke(&mut self, app: &App, now: Instant) {
        self.music.stay_open();
        app.state.lock_nand();
        app.state.woke(now);
        self.ask.take_if(|ask| matches!(ask, Ask::Unlock(_)));
    }

    /// Keys act on their press while unlocking.
    pub fn takes_presses(&self) -> bool {
        matches!(self.ask, Some(Ask::Unlock(_)))
    }

    /// Presses for the keys shown; once through, the change runs.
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

#[cfg(test)]
mod tests;
