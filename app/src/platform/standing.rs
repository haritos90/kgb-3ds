//! One thread asks the console's services, periodically and when ordered.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use server::lock::{CondvarExt, LockExt};
use server::platform::{Threads, Worker};

use crate::period::{LID_EVERY, ORDER_PATIENCE, POLL, SERVICE_PATIENCE, UNWATCHED};

/// What the thread asks the console, one by one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// Sends the ordered backlight.
    Light,
    /// Sends the ordered speed.
    Speed,
    Lid,
    /// Reads HOME and the volume for the button test.
    Pad,
    Status,
    Card,
}

impl Task {
    /// The first one due goes first.
    const ALL: [Task; 6] = [Task::Light, Task::Speed, Task::Lid, Task::Pad, Task::Status, Task::Card];

    /// How often it runs unasked; whole multiples share a wake.
    const fn every(self) -> Option<Duration> {
        match self {
            Task::Light | Task::Speed | Task::Pad => None,
            Task::Lid => Some(LID_EVERY),
            Task::Status | Task::Card => Some(POLL),
        }
    }

    /// Whether a closing app still has it run.
    const fn is_last(self) -> bool {
        matches!(self, Task::Light | Task::Speed)
    }
}

/// One task's place in the plan.
#[derive(Clone, Copy)]
struct Entry {
    /// When its period ends.
    next: Instant,
    /// Ordered to run at once.
    is_ordered: bool,
    /// Its call has not returned; no thread starts another.
    is_running: bool,
}

/// What the thread does next.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    Run(Task),
    /// Sleeps so long, or until woken.
    Rest(Option<Duration>),
    End,
}

/// What a pass of the screen thread asks for.
#[derive(Debug, Default, PartialEq, Eq)]
struct Passed {
    /// The thread rests without end and must be woken.
    wakes: bool,
    /// A thread must start, with this number.
    starts: Option<u32>,
}

/// Who does what, and when; every method takes the time.
struct Plan {
    entries: [Entry; Task::ALL.len()],
    /// The thread at work; one with an older number ends.
    turn: u32,
    /// That thread has not ended.
    is_staffed: bool,
    /// Its running call, and since when.
    call: Option<(Task, Instant)>,
    /// The screen thread's last pass; none once the thread rests.
    passed: Option<Instant>,
    /// Only the last orders run, and then the thread ends.
    is_closing: bool,
}

/// Whether `call`, of a task and since when, outlasts `patience`.
fn is_hung(call: Option<(Task, Instant)>, now: Instant, patience: Duration) -> bool {
    call.is_some_and(|(_, since)| now.saturating_duration_since(since) >= patience)
}

impl Plan {
    fn new(now: Instant) -> Plan {
        let entry = Entry { next: now, is_ordered: false, is_running: false };
        Plan {
            entries: [entry; Task::ALL.len()],
            turn: 0,
            is_staffed: false,
            call: None,
            passed: None,
            is_closing: false,
        }
    }

    /// Nobody reads the answers: HOME, sleep or a system screen.
    fn is_unwatched(&self, now: Instant) -> bool {
        self.passed.is_none_or(|passed| now.saturating_duration_since(passed) >= UNWATCHED)
    }

    /// A pass of the screen thread, which replaces hung threads.
    fn pass(&mut self, now: Instant) -> Passed {
        let wakes = self.is_unwatched(now);
        self.passed = Some(now);
        if wakes {
            self.entries.iter_mut().for_each(|entry| entry.next = now);
        }
        let has_orders = self.entries.iter().any(|entry| entry.is_ordered && !entry.is_running);
        let patience = if has_orders { ORDER_PATIENCE } else { SERVICE_PATIENCE };
        if self.is_closing || (self.is_staffed && !is_hung(self.call, now, patience)) {
            return Passed { wakes, starts: None };
        }
        // The hung thread ends when its call returns.
        self.turn = self.turn.wrapping_add(1);
        (self.is_staffed, self.call) = (true, None);
        Passed { wakes, starts: Some(self.turn) }
    }

    /// Orders `task`; true when the thread must wake.
    fn order(&mut self, task: Task) -> bool {
        !std::mem::replace(&mut self.entries[task as usize].is_ordered, true)
    }

    /// What the thread of `turn` does next.
    fn next(&mut self, turn: u32, now: Instant) -> Step {
        if turn != self.turn {
            return Step::End;
        }
        let is_unwatched = self.is_unwatched(now);
        if is_unwatched {
            // The next pass must wake it, whatever its time.
            self.passed = None;
        }
        let mut rest: Option<Duration> = None;
        for task in Task::ALL {
            let entry = &mut self.entries[task as usize];
            if entry.is_running || self.is_closing && !task.is_last() {
                continue;
            }
            let every = task.every().filter(|_| !is_unwatched);
            let due = every.filter(|_| entry.next <= now);
            if due.is_some() || entry.is_ordered {
                if let Some(every) = due {
                    entry.next = following(entry.next, every, now);
                }
                (entry.is_ordered, entry.is_running) = (false, true);
                self.call = Some((task, now));
                return Step::Run(task);
            }
            if every.is_some() {
                let left = entry.next.saturating_duration_since(now);
                rest = Some(rest.map_or(left, |rest| rest.min(left)));
            }
        }
        if self.is_closing { Step::End } else { Step::Rest(rest) }
    }

    /// The call of `task` returned; true if another thread waits.
    fn returned(&mut self, task: Task, turn: u32) -> bool {
        self.entries[task as usize].is_running = false;
        let is_late = turn != self.turn;
        if !is_late {
            self.call = None;
        }
        is_late
    }

    /// The thread of `turn` ended, or never started.
    fn ended(&mut self, turn: u32) {
        if turn == self.turn {
            self.is_staffed = false;
        }
    }
}

/// The first step after `now` from `next` on, `every` apart.
fn following(next: Instant, every: Duration, now: Instant) -> Instant {
    let late = now.saturating_duration_since(next).as_millis() / every.as_millis();
    next + every.saturating_mul(u32::try_from(late).unwrap_or(u32::MAX).saturating_add(1))
}

/// The thread's plan, and what wakes it.
pub struct Standing {
    plan: Mutex<Plan>,
    wake: Condvar,
}

/// Tells of the thread's end, even by a panic.
struct Shift<'a>(&'a Standing, u32);

impl Drop for Shift<'_> {
    fn drop(&mut self) {
        self.0.plan.locked().ended(self.1);
    }
}

/// Tells of a call's return, even by a panic.
struct Call<'a>(&'a Standing, Task, u32);

impl Drop for Call<'_> {
    fn drop(&mut self) {
        if self.0.plan.locked().returned(self.1, self.2) {
            self.0.wake.notify_all();
        }
    }
}

impl Default for Standing {
    fn default() -> Standing {
        Standing { plan: Mutex::new(Plan::new(Instant::now())), wake: Condvar::new() }
    }
}

impl Standing {
    /// Each pass of the loop: keeps a thread at work.
    pub fn pass<R: Fn(Task) + Send + 'static>(
        self: &Arc<Self>,
        threads: &dyn Threads,
        now: Instant,
        run: impl FnOnce() -> R,
    ) {
        let passed = self.plan.locked().pass(now);
        if let Some(turn) = passed.starts {
            let (standing, run) = (self.clone(), run());
            if threads.spawn(Worker::Standing, Box::new(move || standing.work(turn, &run))).is_err() {
                self.plan.locked().ended(turn);
            }
        } else if passed.wakes {
            self.wake.notify_all();
        }
    }

    /// Has `task` run at once, without waiting for it.
    pub fn order(&self, task: Task) {
        if self.plan.locked().order(task) {
            self.wake.notify_all();
        }
    }

    /// Whether `task` runs right now.
    pub fn is_running(&self, task: Task) -> bool {
        self.plan.locked().entries[task as usize].is_running
    }

    /// The thread ends once backlight and speed are as ordered.
    pub fn close(&self) {
        self.plan.locked().is_closing = true;
        self.wake.notify_all();
    }

    /// Whether the thread still ends, and no call holds it.
    pub fn is_ending(&self, now: Instant) -> bool {
        let plan = self.plan.locked();
        plan.is_staffed && !is_hung(plan.call, now, SERVICE_PATIENCE)
    }

    /// The life of the thread of `turn`.
    fn work(&self, turn: u32, run: &impl Fn(Task)) {
        let _shift = Shift(self, turn);
        let mut plan = self.plan.locked();
        loop {
            plan = match plan.next(turn, Instant::now()) {
                Step::Run(task) => {
                    drop(plan);
                    let call = Call(self, task, turn);
                    run(task);
                    drop(call);
                    self.plan.locked()
                }
                Step::Rest(Some(pause)) => self.wake.wait_timeout_locked(plan, pause),
                Step::Rest(None) => self.wake.wait_locked(plan),
                Step::End => return,
            }
        }
    }
}

#[cfg(test)]
mod tests;
