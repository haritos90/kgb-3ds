//! The scan screen: the outer camera's picture, read for codes.

mod reading;
#[cfg(test)]
pub(super) mod tests;

use std::sync::{Arc, Mutex};
use std::time::Instant;

use server::failure::{Failure, Fault};
use server::lock::LockExt;
use server::platform::Worker;
use server::state::Note;
use ui::Label;
use ui::model::{Bottom, BottomScreen, Command, Key, Line, ScanCard, Status, Tab, Tone, Top, TopScreen, Viewfinder};
use ui::pace::{Pace, Stamp};

use self::reading::{Exchange, Found, Seen};
use super::confirm::Ask;
use super::files::prompts::Blocked;
use super::lane::Lane;
use super::store::adding::{self, Adding};
use super::{Flow, Frame, Keys, Nav, link};
use crate::app::App;
use crate::language;
use crate::period::{SCAN_FOUND_SHOWN, SCAN_PICTURE_WAIT};
use crate::platform::{Camera, Ended, Picture, UpdateStage};

/// Who opened the scan screen; its ending goes back there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// Remote install's chooser: links go to its question.
    RemoteInstall,
    /// The Store's: links go to the question to add one.
    AddStore,
}

/// A code's text as read, handed on once.
#[derive(Debug, PartialEq, Eq)]
pub struct ScannedText(pub String);

/// How the scan screen ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ending {
    Read(ScannedText),
    /// B, Cancel, HOME, sleep, the lid or dark screens.
    Cancelled,
    Failed(Fault),
}

/// Where an open scan stands.
enum Stage {
    /// Opening the camera off the screen thread.
    Opening { lane: Lane<Result<Option<Box<dyn Camera>>, Fault>> },
    /// The camera runs; `fresh_at` is its last new picture.
    Looking { camera: Box<dyn Camera>, fresh_at: Instant },
    /// A code read: the camera is off, its picture stays.
    Found { found: Found, at: Instant },
    /// Ended and handed on: nothing more comes.
    Over,
}

/// The open scan screen: its camera, its reader, its picture.
pub struct Scan {
    caller: Caller,
    stage: Stage,
    exchange: Arc<Exchange>,
    /// The picture on the top screen.
    shown: Option<Picture>,
}

impl Scan {
    /// Starts the camera and reader off the screen thread.
    fn open(app: &App, caller: Caller, now: Instant, lifecycle: Arc<Mutex<()>>) -> Result<Scan, Fault> {
        let exchange = Arc::new(Exchange::default());
        let lane = Lane::default();
        let plat = app.plat.clone();
        let reader = exchange.clone();
        let started = lane.start(app, move || {
            let _serial = lifecycle.locked();
            if reader.is_leaving() {
                return Ok(None);
            }
            let camera = plat.open_camera().map_err(Fault::from)?;
            if reader.is_leaving() {
                drop(camera);
                return Ok(None);
            }
            if let Err(error) = plat.spawn(Worker::Scan, Box::new(move || reading::read(&reader))) {
                drop(camera);
                return Err(Fault::from(error));
            }
            Ok(Some(camera))
        });
        if !started {
            return Err(Failure::NoThread.into());
        }
        let mut scan = Scan { caller, stage: Stage::Opening { lane }, exchange, shown: None };
        if let Some(Ending::Failed(fault)) = scan.poll_opening(now) {
            return Err(fault);
        }
        Ok(scan)
    }

    /// Takes the opened camera once its worker finishes.
    fn poll_opening(&mut self, now: Instant) -> Option<Ending> {
        let Stage::Opening { lane } = &self.stage else { return None };
        let done = lane.take();
        let is_lost = done.is_none() && lane.is_free();
        match done {
            Some(Ok(Some(camera))) => {
                self.stage = Stage::Looking { camera, fresh_at: now };
                None
            }
            Some(Ok(None)) => {
                self.stage = Stage::Over;
                Some(Ending::Cancelled)
            }
            Some(Err(fault)) => {
                self.stage = Stage::Over;
                Some(Ending::Failed(fault))
            }
            None if is_lost => {
                self.stage = Stage::Over;
                Some(Ending::Failed(Failure::CameraFailed.into()))
            }
            None => None,
        }
    }

    /// Shows and offers new pictures; says how the scan ended.
    fn step(&mut self, now: Instant) -> Option<Ending> {
        if matches!(self.stage, Stage::Opening { .. }) {
            return self.poll_opening(now);
        }
        let (camera, fresh_at) = match &mut self.stage {
            Stage::Opening { .. } | Stage::Over => return None,
            Stage::Found { at, .. } if now < *at + SCAN_FOUND_SHOWN => return None,
            Stage::Found { .. } => return self.hand_on(),
            Stage::Looking { camera, fresh_at } => (camera, fresh_at),
        };
        let ended = match camera.ended() {
            Some(Ended::Halted) => Some(Ending::Cancelled),
            Some(Ended::Failed(fault)) => Some(Ending::Failed(fault)),
            None => None,
        };
        if let Some(picture) =
            camera.newest().filter(|picture| self.shown.as_ref().is_none_or(|on| on.seq < picture.seq))
        {
            self.exchange.offer(picture.clone());
            (self.shown, *fresh_at) = (Some(picture), now);
        }
        let is_stale = now >= *fresh_at + SCAN_PICTURE_WAIT;
        if let Some(ending) = ended.or_else(|| is_stale.then(|| Ending::Failed(Failure::CameraFrames.into()))) {
            self.stage = Stage::Over;
            return Some(ending);
        }
        if let Some(found) = self.exchange.take_found() {
            self.exchange.leave();
            self.shown = Some(found.picture.clone());
            // Dropping the camera stops it.
            self.stage = Stage::Found { found, at: now };
        }
        None
    }

    /// The read text, once: the scan is over after it.
    fn hand_on(&mut self) -> Option<Ending> {
        match std::mem::replace(&mut self.stage, Stage::Over) {
            Stage::Found { found, .. } => Some(Ending::Read(ScannedText(found.text))),
            _ => None,
        }
    }

    /// Built again on a new picture, read or camera end.
    fn pace(&self) -> Pace {
        let (newest, is_ended, is_opening, until) = match &self.stage {
            Stage::Opening { lane } => (0, lane.has_result() || lane.is_free(), true, None),
            Stage::Looking { camera, fresh_at } => (
                camera.newest().map_or(0, |picture| picture.seq),
                camera.ended().is_some(),
                false,
                Some(*fresh_at + SCAN_PICTURE_WAIT),
            ),
            Stage::Found { at, .. } => (0, false, false, Some(*at + SCAN_FOUND_SHOWN)),
            Stage::Over => (0, true, false, None),
        };
        let stamp = Stamp::default()
            .with(newest)
            .with(self.exchange.reads())
            .with_flag(is_ended)
            .with_flag(is_opening)
            .with_flag(matches!(self.stage, Stage::Found { .. }));
        Pace::Still { stamp, until }
    }

    /// The picture whole; a read code outlined.
    fn top(&self) -> Top {
        let outline = match &self.stage {
            Stage::Found { found, .. } => Some(found.corners),
            Stage::Opening { .. } | Stage::Looking { .. } | Stage::Over => None,
        };
        Top::Scan(Viewfinder { picture: self.shown.as_ref().map(|picture| picture.pixels.clone()), outline })
    }

    fn bottom(&self) -> Bottom {
        let line = |label: Label, tone: Tone| Line::new(language::string(label), tone);
        // A read code shows no hint from the other polarity.
        let seen = self.exchange.hint().filter(|_| !matches!(self.stage, Stage::Found { .. }));
        let hint = match seen {
            Some(Seen::NoLink) => line(Label::ScanNoLink, Tone::Warn),
            Some(Seen::Refused) => line(Label::ScanRefused, Tone::Bad),
            Some(Seen::Unreadable) => line(Label::ScanUnreadable, Tone::Warn),
            Some(Seen::NotFound) => line(Label::ScanNothing, Tone::Muted),
            None => Line::new("", Tone::Muted),
        };
        Bottom::Scan(ScanCard {
            title: language::string(Label::ScanTitle),
            aim: language::string(Label::ScanAim),
            hint,
            cancel: Command::new(Key::B, language::string(Label::ButtonCancel)),
        })
    }

    /// Both screens: no status bar, no key line, no tabs.
    fn screens(&self, status: Status, tab: Tab) -> (TopScreen, BottomScreen) {
        let top =
            TopScreen { status, body: self.top(), hints: Vec::new(), has_tabs: false, screenshot: None, held: None };
        (top, BottomScreen { tab, body: self.bottom(), prompt: None, flow: None, held: None })
    }
}

impl Drop for Scan {
    /// The reader ends; the camera stops as its box drops.
    fn drop(&mut self) {
        self.exchange.leave();
    }
}

/// The scan screen, while open.
#[derive(Default)]
pub struct Scanning {
    open: Option<Scan>,
    /// Serializes camera open and close off the screen thread.
    lifecycle: Arc<Mutex<()>>,
}

impl Scanning {
    /// Whether the camera's screen is open.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// How the open scan screen draws; none while closed.
    pub fn pace(&self) -> Option<Pace> {
        self.open.as_ref().map(Scan::pace)
    }
}

impl Nav {
    /// Opens the scan screen; a failed start ends it.
    pub(super) fn open_scan(&mut self, app: &App, caller: Caller) {
        match Scan::open(app, caller, Instant::now(), self.scan.lifecycle.clone()) {
            Ok(scan) => self.scan.open = Some(scan),
            Err(fault) => self.scan_ended(app, caller, Ending::Failed(fault)),
        }
    }

    /// B or Cancel ends the scan; none without a scan.
    pub(super) fn scan_input(&mut self, app: &App, keys: &Keys) -> Option<Flow> {
        let caller = self.scan.open.as_ref()?.caller;
        if !keys.is_pressed(Key::B) {
            return Some(Flow::Still);
        }
        self.scan.open = None;
        self.scan_ended(app, caller, Ending::Cancelled);
        Some(Flow::Stay)
    }

    /// The scan screen's two screens; none when none shows.
    #[inline(never)]
    pub(super) fn scan_screens(&mut self, frame: &Frame, status: &Status) -> Option<(TopScreen, BottomScreen)> {
        let stepped = self.scan.open.as_mut().and_then(|scan| Some((scan.caller, scan.step(frame.now)?)));
        if let Some((caller, ending)) = stepped {
            self.scan.open = None;
            self.scan_ended(frame.app, caller, ending);
        }
        Some(self.scan.open.as_ref()?.screens(status.clone(), self.tab))
    }

    /// Dark screens, an update or a countdown end the scan.
    pub fn follow_camera(&mut self, app: &App, is_lit: bool) {
        let is_taken = self.update_stage(app) != UpdateStage::Idle || self.plan.counting().is_some();
        if (!is_lit || is_taken)
            && let Some(scan) = self.scan.open.take()
        {
            self.scan_ended(app, scan.caller, Ending::Cancelled);
        }
    }

    /// The one hand-over: the ending goes to its caller.
    fn scan_ended(&mut self, app: &App, caller: Caller, ending: Ending) {
        if let Ending::Failed(fault) = &ending {
            app.state.log(Note::scan_failed(fault.clone()));
        }
        let chooser = || match caller {
            Caller::RemoteInstall => link::choosing(app),
            Caller::AddStore => Ask::AddStore(Adding::From),
        };
        self.open(match (ending, caller) {
            (Ending::Read(ScannedText(text)), Caller::RemoteInstall) => link::entry(app, &text),
            (Ending::Read(ScannedText(text)), Caller::AddStore) => adding::entry(app, &text),
            (Ending::Cancelled, _) => chooser(),
            (Ending::Failed(fault), _) => {
                let (name, why) = (String::new(), Blocked::Scan(fault.failure));
                Ask::BlockedThen { name, why, then: Box::new(chooser()) }
            }
        });
    }
}
