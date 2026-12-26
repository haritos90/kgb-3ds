//! Between the screens and the sound thread.

use std::io;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use super::Frame;
use super::player::{Command, Event, Output, Player, Start, Status, View};
use crate::failure::Fault;
use crate::lock::LockExt;
use crate::period::MUSIC_STEP;
use crate::platform::Fs;

#[derive(Default)]
struct Inner {
    commands: Vec<Command>,
    view: View,
    events: Vec<Event>,
    is_quitting: bool,
    is_done: bool,
    /// Why sound did not start.
    refusal: Option<Fault>,
    /// Since when the output closes, while it does.
    closing: Option<Instant>,
    /// Commands sent, and those a turn has applied.
    sent: u64,
    applied: u64,
}

/// Stand-in output while stopped and hardware is closed.
struct Silent;

impl Output for Silent {
    fn block(&mut self, _: usize) -> &mut [Frame] {
        &mut []
    }

    fn queue(&mut self, _: usize, _: usize) -> bool {
        false
    }

    fn is_done(&self, _: usize) -> bool {
        true
    }

    fn heard(&self) -> usize {
        0
    }

    fn set_rate(&mut self, _: u32) {}

    fn set_paused(&mut self, _: bool) {}

    fn set_volume(&mut self, _: f32) {}

    fn clear(&mut self) {}
}

/// Atomic view, pending queue state, and applied sequence.
pub struct Snapshot {
    pub view: View,
    pub has_queued: bool,
    pub applied: u64,
}

/// Commands one way, the view and events the other.
#[derive(Default)]
pub struct Link {
    inner: Mutex<Inner>,
    wake: Condvar,
}

impl Link {
    /// New link initialized with persisted preferences.
    pub fn with_start(start: Start) -> Link {
        Link { inner: Mutex::new(Inner { view: start.initial_view(), ..Inner::default() }), wake: Condvar::new() }
    }

    pub fn send(&self, command: Command) -> u64 {
        let mut inner = self.inner.locked();
        inner.commands.push(command);
        inner.sent += 1;
        let seq = inner.sent;
        drop(inner);
        self.wake.notify_all();
        seq
    }

    pub fn view(&self) -> View {
        self.inner.locked().view.clone()
    }

    /// Current view, pending queue flag, and applied sequence.
    pub fn snapshot(&self) -> Snapshot {
        let inner = self.inner.locked();
        Snapshot { view: inner.view.clone(), has_queued: inner.applied < inner.sent, applied: inner.applied }
    }

    /// Since when sound's service closes, while it does.
    pub fn closing_since(&self) -> Option<Instant> {
        self.inner.locked().closing
    }

    pub fn take_events(&self) -> Vec<Event> {
        std::mem::take(&mut self.inner.locked().events)
    }

    /// Why sound did not start, once it ended so.
    pub fn refusal(&self) -> Option<Fault> {
        self.inner.locked().refusal.clone()
    }

    /// True once the sound thread has exited.
    pub fn is_done(&self) -> bool {
        self.inner.locked().is_done
    }

    /// Exit outcome once done: optional refusal, read atomically.
    pub fn ended(&self) -> Option<Option<Fault>> {
        let inner = self.inner.locked();
        inner.is_done.then(|| inner.refusal.clone())
    }

    /// Waits up to `limit` until every command sent was applied.
    pub fn settle(&self, limit: Duration) -> bool {
        let inner = self.inner.locked();
        let waited = self.wake.wait_timeout_while(inner, limit, |inner| inner.applied < inner.sent && !inner.is_done);
        waited.is_ok_and(|(inner, _)| inner.applied >= inner.sent)
    }

    /// Asks the sound thread to end.
    pub fn quit(&self) {
        self.inner.locked().is_quitting = true;
        self.wake.notify_all();
    }

    /// Waits up to `limit` for the sound thread to end.
    pub fn wait_done(&self, limit: Duration) -> bool {
        let inner = self.inner.locked();
        let waited = self.wake.wait_timeout_while(inner, limit, |inner| !inner.is_done);
        waited.is_ok_and(|(inner, _)| inner.is_done)
    }

    /// One turn of the sound thread: commands, sound, view.
    pub fn turn(&self, player: &mut Player, fs: &dyn Fs, out: &mut dyn Output) -> bool {
        let (commands, sent) = {
            let mut inner = self.inner.locked();
            (std::mem::take(&mut inner.commands), inner.sent)
        };
        for command in commands {
            player.apply(command, fs, out);
        }
        player.step(fs, out);
        if player.status() == Status::Stopped {
            out.clear();
        }
        self.publish(player.view(out), player.take_events(), sent)
    }

    fn publish(&self, view: View, events: Vec<Event>, sent: u64) -> bool {
        let mut inner = self.inner.locked();
        inner.view = view;
        inner.events.extend(events);
        inner.applied = sent;
        let goes_on = !inner.is_quitting;
        drop(inner);
        self.wake.notify_all();
        goes_on
    }

    /// Sleeps until a command, or a step while sound plays.
    pub fn rest(&self, player: &Player) {
        if player.is_searching() {
            return;
        }
        let inner = self.inner.locked();
        let is_idle = |inner: &mut Inner| inner.commands.is_empty() && !inner.is_quitting;
        if player.status() == Status::Playing {
            drop(self.wake.wait_timeout_while(inner, MUSIC_STEP, is_idle));
        } else {
            drop(self.wake.wait_while(inner, is_idle));
        }
    }

    /// The sound thread's whole life; `out` closes before it ends.
    pub fn run(&self, fs: &dyn Fs, mut out: Box<dyn Output>) {
        let mut player = Player::new();
        while self.turn(&mut player, fs, out.as_mut()) {
            self.rest(&player);
        }
        out.clear();
        drop(out);
        self.end(None);
    }

    /// Runs the sound thread, opening output only while live.
    pub fn run_lazy(&self, fs: &dyn Fs, start: Start, mut open: impl FnMut() -> io::Result<Box<dyn Output>>) {
        let mut player = Player::starting(start);
        let mut out: Option<Box<dyn Output>> = None;
        loop {
            let (commands, sent) = {
                let mut inner = self.inner.locked();
                (std::mem::take(&mut inner.commands), inner.sent)
            };
            for command in commands {
                if matches!(command, Command::Play { .. }) && out.is_none() {
                    match open() {
                        Ok(mut opened) => {
                            opened.set_volume(player.volume_level());
                            player.output_reset();
                            out = Some(opened);
                        }
                        Err(cause) => return self.refuse(&cause),
                    }
                }
                match out.as_deref_mut() {
                    Some(active) => player.apply(command, fs, active),
                    None => player.apply(command, fs, &mut Silent),
                }
                if player.status() == Status::Stopped {
                    self.close(&mut out, &mut player);
                }
            }
            player.step(fs, out.as_deref_mut().unwrap_or(&mut Silent));
            if player.status() == Status::Stopped {
                self.close(&mut out, &mut player);
            }
            let view = player.view(out.as_deref().unwrap_or(&Silent));
            if !self.publish(view, player.take_events(), sent) {
                break;
            }
            self.rest(&player);
        }
        self.close(&mut out, &mut player);
        self.end(None);
    }

    /// Shows view and messages first: closing may hang.
    fn close(&self, out: &mut Option<Box<dyn Output>>, player: &mut Player) {
        let Some(mut old) = out.take() else { return };
        let (view, events) = (player.view(&Silent), player.take_events());
        {
            let mut inner = self.inner.locked();
            (inner.view, inner.closing) = (view, Some(Instant::now()));
            inner.events.extend(events);
        }
        old.clear();
        drop(old);
        player.output_reset();
        self.inner.locked().closing = None;
    }

    /// Sound could not start: `cause` says why.
    pub fn refuse(&self, cause: &io::Error) {
        self.end(Some(Fault::of_io(cause)));
    }

    /// Marks the link ended if the worker exited unexpectedly.
    pub fn finish(&self) {
        let mut inner = self.inner.locked();
        if !inner.is_done {
            inner.is_done = true;
            drop(inner);
            self.wake.notify_all();
        }
    }

    fn end(&self, refusal: Option<Fault>) {
        let mut inner = self.inner.locked();
        (inner.refusal, inner.is_done) = (refusal, true);
        drop(inner);
        self.wake.notify_all();
    }
}

#[cfg(test)]
mod tests;
