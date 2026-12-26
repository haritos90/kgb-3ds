//! The player beside the screens: its thread, commands and view.

pub mod lid_keys;
pub mod mix;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use server::config::{MAX_MUSIC_VOLUME, Settings};
use server::failure::Fault;
use server::lock::LockExt;
use server::music::firmware::{self, Made};
use server::music::link::Link;
use server::music::player::{Command, Event, Start, View};
use server::music::queue::Track;
use server::paths;
use server::period::MUSIC_QUIT_WAIT;
use server::platform::Worker;
use server::state::Note;

use crate::app::App;
use crate::period::CHANGE_WAIT;

#[derive(Default)]
struct Inner {
    link: Option<Arc<Link>>,
    view: View,
    /// Why sound could not start, until tried again.
    refusal: Option<Fault>,
    /// The lid shut and headphones in, as last told.
    told: Option<(bool, bool)>,
    /// The last Play, for Try again.
    last_play: Option<Command>,
    /// Unapplied Play sequence keeping audio active while priming.
    priming_seq: Option<u64>,
    /// Unapplied Stop sequence fencing stale live snapshots.
    stop_seq: Option<u64>,
    /// Unapplied Suspend; a stuck sound thread holds off no sleep.
    suspend_seq: Option<u64>,
    /// Unapplied path remaps applied until the worker catches up.
    pending_remaps: Vec<(u64, String, String)>,
    /// Monotonic counter incremented on every `Command::Play`.
    play_gen: u32,
}

impl Inner {
    fn forget_link(&mut self) {
        (self.link, self.told) = (None, None);
        (self.priming_seq, self.stop_seq, self.suspend_seq) = (None, None, None);
        self.pending_remaps.clear();
    }
}

fn remap_track_slice(tracks: &mut Arc<[Track]>, from: &str, to: &str) {
    if !tracks.iter().any(|track| paths::remap_prefix(&track.path, from, to).is_some()) {
        return;
    }
    let updated: Vec<Track> = tracks
        .iter()
        .map(|track| match paths::remap_prefix(&track.path, from, to) {
            Some(path) => Track { path, ..track.clone() },
            None => track.clone(),
        })
        .collect();
    *tracks = updated.into();
}

/// Marks the link finished if the sound thread unwinds.
struct EndGuard(Arc<Link>);

impl Drop for EndGuard {
    fn drop(&mut self) {
        self.0.finish();
    }
}

fn stopped_view(settings: &Settings) -> View {
    View {
        shuffle: settings.music_shuffle,
        repeat: settings.music_repeat,
        volume: settings.music_volume.min(MAX_MUSIC_VOLUME),
        ..View::default()
    }
}

fn stopped_from(view: &View) -> View {
    View { shuffle: view.shuffle, repeat: view.repeat, volume: view.volume, ..View::default() }
}

/// The sound thread, started by the first song.
#[derive(Default)]
pub struct Music {
    inner: Mutex<Inner>,
    /// Lock-free flag set while audio plays or primes.
    audio_active: Arc<AtomicBool>,
}

impl Music {
    /// Starts with persisted shuffle, repeat and volume preferences.
    pub fn from_settings(settings: &Settings) -> Music {
        Music {
            inner: Mutex::new(Inner { view: stopped_view(settings), ..Inner::default() }),
            audio_active: Arc::default(),
        }
    }

    /// What the player showed last frame.
    pub fn view(&self) -> View {
        self.inner.locked().view.clone()
    }

    /// Path of the active song while playing or paused.
    pub fn live_path(&self) -> Option<String> {
        let view = self.view();
        let tracks = view.tracks.as_ref().filter(|_| view.is_live())?;
        Some(tracks.get(view.now?)?.path.clone())
    }

    pub fn refusal(&self) -> Option<Fault> {
        self.inner.locked().refusal.clone()
    }

    /// Whether a song plays, or sound's service opens or closes.
    pub fn keeps_awake(&self, now: Instant) -> bool {
        let inner = self.inner.locked();
        let closing = inner.link.as_ref().and_then(|link| link.closing_since());
        let is_changing = inner.priming_seq.is_some() || inner.stop_seq.is_some() || closing.is_some();
        let is_late = closing.is_some_and(|since| now.saturating_duration_since(since) >= CHANGE_WAIT);
        inner.view.keeps_awake() || is_changing && !is_late && inner.suspend_seq.is_none()
    }

    /// Lock-free flag true while sound is playing or priming.
    pub fn audio_active_flag(&self) -> Arc<AtomicBool> {
        self.audio_active.clone()
    }

    /// Monotonic counter incremented on every `Command::Play`.
    pub fn play_generation(&self) -> u32 {
        self.inner.locked().play_gen
    }

    /// True while a worker link still awaits follow-up.
    pub fn has_link(&self) -> bool {
        self.inner.locked().link.is_some()
    }

    /// The sound thread started and has not ended yet.
    pub fn is_running(&self) -> bool {
        self.inner.locked().link.as_ref().is_some_and(|link| !link.is_done())
    }

    /// Hands `command` to the player, starting it first.
    pub fn send(&self, app: &App, command: Command) {
        let mut inner = self.inner.locked();
        let is_play = matches!(command, Command::Play { .. });
        let is_stop = matches!(command, Command::Stop);
        let is_suspend = matches!(command, Command::Suspend);
        let remap = match &command {
            Command::RemapPaths { from, to } => Some((from.clone(), to.clone())),
            _ => None,
        };
        if is_play {
            inner.play_gen = inner.play_gen.wrapping_add(1);
            inner.last_play = Some(command.clone());
        }
        if let Some((from, to)) = &remap
            && let Some(Command::Play { tracks, .. }) = &mut inner.last_play
        {
            remap_track_slice(tracks, from, to);
        }
        if inner.refusal.is_some() {
            return;
        }
        if inner.link.as_ref().is_some_and(|link| link.is_done()) {
            inner.forget_link();
            self.audio_active.store(false, Ordering::Release);
        }
        if remap.is_some() && inner.link.is_none() {
            return;
        }
        let seq = if let Some(link) = &inner.link {
            Some(link.send(command))
        } else {
            let lid = (app.plat.is_lid_closed(), app.plat.has_headphones());
            if let Some(link) = start(app, lid) {
                inner.told = Some(lid);
                let seq = link.send(command);
                inner.link = Some(link);
                Some(seq)
            } else {
                None
            }
        };
        if is_stop {
            inner.stop_seq = seq;
            inner.view = stopped_from(&inner.view);
            inner.priming_seq = None;
            inner.pending_remaps.clear();
            self.audio_active.store(false, Ordering::Release);
        } else if let Some((from, to)) = remap {
            if let Some(tracks) = &mut inner.view.tracks {
                remap_track_slice(tracks, &from, &to);
            }
            if let Some(seq) = seq {
                inner.pending_remaps.push((seq, from, to));
            }
        } else if seq.is_none() || is_suspend {
            inner.priming_seq = None;
            self.audio_active.store(false, Ordering::Release);
        } else if is_play {
            inner.priming_seq = seq;
            self.audio_active.store(true, Ordering::Release);
        }
    }

    /// Forgets the refusal and plays the last song again.
    pub fn try_again(&self, app: &App) -> bool {
        let play = {
            let mut inner = self.inner.locked();
            inner.refusal = None;
            inner.last_play.take()
        };
        if let Some(play) = play {
            self.send(app, play);
            true
        } else {
            false
        }
    }

    /// Each frame: takes lid and headphones, updates the view.
    pub fn follow(&self, app: &App, is_lid_shut: bool, has_headphones: bool) {
        let mut inner = self.inner.locked();
        let Some(link) = inner.link.clone() else { return };
        let ended = link.ended();
        for event in link.take_events() {
            app.state.log(match event {
                Event::Failed { path, cause } => Note::play_failed(&path, &cause),
                Event::FailedMore { songs } => Note::play_failed_more(songs as u64),
                Event::Starved { path } => Note::play_starved(&path),
            });
        }
        if let Some(refusal) = ended {
            inner.forget_link();
            inner.view = stopped_view(&app.state.settings());
            inner.refusal = refusal;
            self.audio_active.store(false, Ordering::Release);
            return;
        }
        let snapshot = link.snapshot();
        inner.pending_remaps.retain(|(seq, _, _)| snapshot.applied < *seq);
        inner.suspend_seq = inner.suspend_seq.filter(|seq| snapshot.applied < *seq);
        if inner.priming_seq.is_some_and(|seq| snapshot.applied >= seq || !snapshot.has_queued) {
            inner.priming_seq = None;
        }
        let is_fenced = inner.stop_seq.is_some_and(|seq| snapshot.applied < seq);
        let view = if is_fenced {
            self.audio_active.store(inner.priming_seq.is_some(), Ordering::Release);
            inner.view.clone()
        } else {
            inner.stop_seq = None;
            let mut next_view = snapshot.view;
            if let Some(tracks) = &mut next_view.tracks {
                for (_, from, to) in &inner.pending_remaps {
                    remap_track_slice(tracks, from, to);
                }
            }
            self.audio_active.store(next_view.keeps_awake() || inner.priming_seq.is_some(), Ordering::Release);
            inner.view = next_view.clone();
            next_view
        };
        let lid = (is_lid_shut, has_headphones);
        if inner.told != Some(lid) {
            inner.told = Some(lid);
            link.send(Command::Lid { is_closed: is_lid_shut, has_headphones });
        }
        drop(inner);
        let settings = app.state.settings();
        if settings.music_shuffle != view.shuffle
            || settings.music_repeat != view.repeat
            || settings.music_volume != view.volume
        {
            app.update_settings(|saved| {
                saved.music_shuffle = view.shuffle;
                saved.music_repeat = view.repeat;
                saved.music_volume = view.volume;
            });
        }
    }

    /// The HOME Menu took over: the song waits there.
    pub fn suspended(&self) {
        let mut inner = self.inner.locked();
        inner.priming_seq = None;
        self.audio_active.store(false, Ordering::Release);
        inner.suspend_seq = inner.link.as_ref().map(|link| link.send(Command::Suspend));
    }

    /// Ends the sound thread before its service closes.
    pub fn quit(&self) {
        let mut inner = self.inner.locked();
        let link = inner.link.take();
        inner.forget_link();
        inner.view = View::default();
        self.audio_active.store(false, Ordering::Release);
        drop(inner);
        if let Some(link) = link {
            link.quit();
            link.wait_done(MUSIC_QUIT_WAIT);
        }
    }

    /// Waits up to `limit` until the player took every command.
    #[cfg(test)]
    pub fn settle(&self, limit: Duration) {
        let link = self.inner.locked().link.clone();
        if let Some(link) = link {
            link.settle(limit);
        }
    }
}

impl Drop for Music {
    fn drop(&mut self) {
        self.quit();
    }
}

/// Starts the sound thread; none when no thread was free.
fn start(app: &App, (is_lid_closed, has_headphones): (bool, bool)) -> Option<Arc<Link>> {
    let settings = app.state.settings();
    let initial = Start {
        is_lid_closed,
        has_headphones,
        shuffle: settings.music_shuffle,
        repeat: settings.music_repeat,
        volume: settings.music_volume,
    };
    let link = Arc::new(Link::with_start(initial));
    let (sound, plat, card, state) = (link.clone(), app.plat.clone(), app.sd.clone(), app.state.clone());
    let run = Box::new(move || {
        let _guard = EndGuard(sound.clone());
        match firmware::make(plat.as_ref(), card.as_ref(), plat.region()) {
            Ok(Made::Written) => state.log(Note::sound_firmware_made(firmware::PATH)),
            Ok(Made::Present) => {}
            Err(cause) => return sound.refuse(&cause),
        }
        sound.run_lazy(card.as_ref(), initial, || plat.open_sound());
    });
    if let Err(cause) = app.plat.spawn(Worker::Music, run) {
        app.state.log(Note::worker_not_started(Worker::Music.as_str(), &cause));
        return None;
    }
    Some(link)
}

#[cfg(test)]
mod tests;
