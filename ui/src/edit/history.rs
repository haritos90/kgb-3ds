//! Undo and redo: edits kept in steps, oldest dropped first.

use std::collections::VecDeque;

/// What undo history and the yank register may hold together.
pub const UNDO_CAP_BYTES: usize = 48 << 10;

/// At byte `at`, `removed` became `added`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Edit {
    pub at: usize,
    pub removed: String,
    pub added: String,
}

impl Edit {
    fn text_bytes(&self) -> usize {
        self.removed.capacity() + self.added.capacity()
    }

    fn is_empty(&self) -> bool {
        self.removed == self.added
    }

    /// Takes in `next`, made right after it; false when apart.
    fn absorb(&mut self, next: &Edit) -> bool {
        let end = self.at + self.added.len();
        if next.removed.is_empty() && next.at == end {
            self.added.push_str(&next.added);
            return true;
        }
        if !next.added.is_empty() || next.at + next.removed.len() != end {
            return false;
        }
        // Erasing what this added first, then what stood before it.
        let kept = self.added.len().saturating_sub(next.removed.len());
        let before = next.removed.len() - (self.added.len() - kept);
        self.added.truncate(kept);
        self.at -= before;
        self.removed.insert_str(0, &next.removed[..before]);
        true
    }
}

/// Edits undone together, and the caret before and after.
#[derive(Clone, Debug, Default)]
pub struct Step {
    pub edits: Vec<Edit>,
    pub before: usize,
    pub after: usize,
}

impl Step {
    fn bytes(&self) -> usize {
        self.edits.capacity() * size_of::<Edit>() + self.edits.iter().map(Edit::text_bytes).sum::<usize>()
    }
}

/// How an edit joins the step before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    /// It is a step of its own.
    Alone,
    /// Typed: joins typing that ended where it starts.
    Typing,
    /// Erased before the caret: joins erasing that began there.
    Erasing,
}

/// The last step, and whether edits may still join it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    Closed,
    Typing,
    Erasing,
    /// Every edit joins, until closed.
    Held,
    /// Held; the next edit starts a step.
    HeldNew,
    /// Held, but too large to keep: edits go unrecorded.
    Lost,
}

/// Steps done and undone, within a cap of bytes.
pub struct History {
    steps: VecDeque<Step>,
    /// Steps done; those after them can be redone.
    done: usize,
    /// Steps dropped off the front, so positions stay comparable.
    dropped: u64,
    /// The position whose text was saved, while still reachable.
    saved: Option<u64>,
    open: Open,
    room: usize,
}

impl History {
    pub fn new() -> History {
        History {
            steps: VecDeque::new(),
            done: 0,
            dropped: 0,
            saved: Some(0),
            open: Open::Closed,
            room: UNDO_CAP_BYTES,
        }
    }

    /// Where the text stands, in steps since it was read.
    fn position(&self) -> u64 {
        self.dropped + self.done as u64
    }

    pub fn is_saved(&self) -> bool {
        self.saved == Some(self.position())
    }

    pub fn mark_saved(&mut self) {
        self.close();
        self.saved = Some(self.position());
    }

    pub fn can_undo(&self) -> bool {
        self.done > 0
    }

    pub fn can_redo(&self) -> bool {
        self.done < self.steps.len()
    }

    pub fn held_bytes(&self) -> usize {
        self.steps.capacity() * size_of::<Step>() + self.steps.iter().map(Step::bytes).sum::<usize>()
    }

    /// Lets the steps hold at most `room` bytes.
    pub fn fit(&mut self, room: usize) {
        self.room = room;
        self.trim();
    }

    /// Every edit joins one step until `close`.
    pub fn hold(&mut self) {
        self.close();
        self.open = Open::HeldNew;
    }

    /// Ends a hold; true when its step changed nothing.
    pub fn release(&mut self) -> bool {
        let is_dropped = self.close();
        self.open = Open::Closed;
        is_dropped
    }

    /// Ends the last step; true when it was empty.
    pub fn close(&mut self) -> bool {
        let is_open = matches!(self.open, Open::Typing | Open::Erasing | Open::Held);
        self.open = match self.open {
            Open::Held | Open::HeldNew | Open::Lost => Open::HeldNew,
            _ => Open::Closed,
        };
        if !is_open {
            return false;
        }
        let Some(step) = self.steps.back_mut() else { return false };
        step.edits.retain(|edit| !edit.is_empty());
        if step.edits.is_empty() {
            self.steps.pop_back();
            self.done -= 1;
            return true;
        }
        step.edits.shrink_to_fit();
        step.edits.iter_mut().for_each(|edit| {
            edit.removed.shrink_to_fit();
            edit.added.shrink_to_fit();
        });
        false
    }

    /// Ends a run of typing or erasing; a hold stays.
    pub fn end_run(&mut self) {
        if matches!(self.open, Open::Typing | Open::Erasing) {
            self.close();
        }
    }

    /// Keeps `edit`; `before` and `after` are the caret's places.
    pub fn record(&mut self, edit: Edit, before: usize, after: usize, join: Join) {
        if self.open == Open::Lost {
            return;
        }
        let joins = match (self.open, join) {
            (Open::Held, _) => true,
            (Open::Typing, Join::Typing) | (Open::Erasing, Join::Erasing) => self.ends_at(&edit),
            _ => false,
        };
        if joins {
            self.join(edit, after);
        } else {
            self.close();
            self.begin(Step { edits: vec![edit], before, after });
        }
        self.open = match (self.open, join) {
            (Open::Held | Open::HeldNew, _) => Open::Held,
            (_, Join::Typing) => Open::Typing,
            (_, Join::Erasing) => Open::Erasing,
            (_, Join::Alone) => Open::Closed,
        };
        self.trim();
    }

    /// Whether `edit` continues the last step's last edit.
    fn ends_at(&self, edit: &Edit) -> bool {
        let last = self.steps.back().and_then(|step| step.edits.last());
        last.is_some_and(|last| edit.at == last.at + last.added.len() || edit.at + edit.removed.len() == last.at)
    }

    fn join(&mut self, edit: Edit, after: usize) {
        let Some(step) = self.steps.back_mut() else { return };
        step.after = after;
        let is_absorbed = step.edits.last_mut().is_some_and(|last| last.absorb(&edit));
        if !is_absorbed {
            step.edits.push(edit);
        }
    }

    /// Starts `step`; the steps that could be redone go.
    fn begin(&mut self, step: Step) {
        self.steps.truncate(self.done);
        if self.saved.is_some_and(|saved| saved > self.position()) {
            self.saved = None;
        }
        self.steps.push_back(step);
        self.done += 1;
    }

    /// Drops oldest steps, then newest undone ones, past the room.
    fn trim(&mut self) {
        while self.held_bytes() > self.room && !self.steps.is_empty() {
            if self.done == 0 {
                self.steps.pop_back();
                continue;
            }
            self.steps.pop_front();
            self.dropped += 1;
            self.done -= 1;
            if self.steps.is_empty() {
                self.open = match self.open {
                    Open::Held => Open::Lost,
                    Open::Typing | Open::Erasing => Open::Closed,
                    other => other,
                };
            }
        }
        if self.saved.is_some_and(|saved| saved < self.dropped || saved > self.dropped + self.steps.len() as u64) {
            self.saved = None;
        }
    }

    /// The step to undo, now counted as undone.
    pub fn undo(&mut self) -> Option<&Step> {
        self.close();
        self.done = self.done.checked_sub(1)?;
        self.steps.get(self.done)
    }

    /// The step to redo, now counted as done.
    pub fn redo(&mut self) -> Option<&Step> {
        self.close();
        let step = self.steps.get(self.done)?;
        self.done += 1;
        Some(step)
    }
}

impl Default for History {
    fn default() -> History {
        History::new()
    }
}
