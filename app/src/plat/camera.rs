//! Whole pictures from the outer camera, on its own thread.

use std::ffi::{c_int, c_void};
use std::io::{self, ErrorKind};
use std::mem::ManuallyDrop;
use std::sync::{Arc, Condvar, Mutex};

use ctru_sys::{
    CAMU_Activate, CAMU_ClearBuffer, CAMU_GetBufferErrorInterruptEvent, CAMU_GetMaxBytes, CAMU_IsBusy,
    CAMU_SetAutoExposure, CAMU_SetAutoWhiteBalance, CAMU_SetFrameRate, CAMU_SetNoiseFilter, CAMU_SetOutputFormat,
    CAMU_SetReceiving, CAMU_SetSize, CAMU_SetTransferBytes, CAMU_SetTrimming, CAMU_SetTrimmingParamsCenter,
    CAMU_StartCapture, CAMU_StopCapture, CONTEXT_A, FRAME_RATE_30, Handle, OUTPUT_RGB_565, PORT_CAM1, R_DESCRIPTION,
    RD_BUSY, RESET_STICKY, SELECT_NONE, SELECT_OUT1, SIZE_CTR_TOP_LCD, camExit, camInit, svcCloseHandle,
    svcCreateEvent, svcSignalEvent, svcSleepThread, svcWaitSynchronizationN,
};
use server::failure::{Failure, Fault};
use server::lock::{CondvarExt, LockExt};

use super::result::{check, detail};
use super::{MAIN_CORE, thread};
use crate::crash;
use crate::period::{CAMERA_BUSY_PAUSE, CAMERA_STOP_WAIT, CHANGE_WAIT};
use crate::platform::{Camera, Ended, HEIGHT, Lifecycle, PIXELS, Picture, Recoveries, WIDTH};

/// Above the screen thread, so that no transfer is missed.
const PRIORITY: c_int = 0x1A;
const STACK_BYTES: usize = 0x8000;
/// Pictures to fill: one being written, one shown, one read.
const FRAMES: usize = 3;
/// The transfer buffer, in cache lines of pixels.
const BLOCK: usize = 16;
const BLOCKS: usize = PIXELS / BLOCK;
const FRAME_BYTES: u32 = (PIXELS * size_of::<u16>()) as u32;
const CAM_WIDTH: i16 = WIDTH as i16;
const CAM_HEIGHT: i16 = HEIGHT as i16;
/// Checks for the last transfer's end, a pause apart.
const BUSY_CHECKS: u32 = 200;
const BUSY_PAUSE_NS: i64 = CAMERA_BUSY_PAUSE.as_nanos() as i64;
/// A wait without end.
const FOREVER: i64 = -1;
/// The handles waited on, in this order.
const STOP: usize = 0;
const RECEIVED: usize = 1;
const BUFFER_ERROR: usize = 2;

/// Pixels on a cache line of their own.
#[derive(Clone, Copy)]
#[repr(C, align(32))]
struct Block([u16; BLOCK]);

/// What the capture thread and the screen share.
struct Shared {
    state: Mutex<State>,
    /// Told once the thread has let everything go.
    over: Condvar,
}

struct State {
    /// The stop event, until the thread closes it.
    stop: Option<Handle>,
    newest: Option<Picture>,
    /// Pictures to write into; one held elsewhere is passed over.
    spare: Vec<Arc<[u16]>>,
    ended: Option<Ended>,
    is_stopping: bool,
    is_over: bool,
}

impl Shared {
    /// Signals the capture thread to stop, without waiting.
    fn signal_stop(&self) {
        let mut state = self.state.locked();
        state.is_stopping = true;
        if let Some(stop) = state.stop {
            // SAFETY: the open event, closed only under this lock.
            check(unsafe { svcSignalEvent(stop) }).ok();
        }
    }

    fn is_stopping(&self) -> bool {
        self.state.locked().is_stopping
    }

    /// Signals the stop and waits; false if the thread lingers.
    fn stop_and_wait(&self) -> bool {
        let mut state = self.state.locked();
        state.is_stopping = true;
        if let Some(stop) = state.stop {
            // SAFETY: the open event, closed only under this lock.
            check(unsafe { svcSignalEvent(stop) }).ok();
        }
        self.over.wait_timeout_while_locked(state, CAMERA_STOP_WAIT, |state| !state.is_over).is_over
    }
}

/// The running capture, for the applet hook and the exit.
static RUNNING: Mutex<Option<Arc<Shared>>> = Mutex::new(None);
/// Refuses opens while suspended or closing.
static LIFECYCLE: Lifecycle = Lifecycle::here(CHANGE_WAIT);

/// Stops any running capture and waits; run by `LIFECYCLE`.
fn stop_running() -> bool {
    let running = RUNNING.locked().clone();
    running.is_none_or(|shared| shared.stop_and_wait())
}

/// Halts any capture and blocks new opens until resumed.
pub fn suspend() -> bool {
    LIFECYCLE.suspend(|_| stop_running())
}

/// Allows new camera opens again after suspend or sleep.
pub fn resume() {
    LIFECYCLE.resume();
}

/// A session already halted when suspended before open.
fn halted_session() -> Box<dyn Camera> {
    let state = State {
        stop: None,
        newest: None,
        spare: Vec::new(),
        ended: Some(Ended::Halted),
        is_stopping: true,
        is_over: true,
    };
    Box::new(Session { shared: Arc::new(Shared { state: Mutex::new(state), over: Condvar::new() }) })
}

/// Starts the outer camera on its own thread.
pub fn open() -> io::Result<Box<dyn Camera>> {
    LIFECYCLE.open_if_here(start).unwrap_or_else(|| Ok(halted_session()))
}

fn start() -> io::Result<Box<dyn Camera>> {
    if !stop_running() {
        return Err(Failure::CameraBusy.io(ErrorKind::Other));
    }
    let mut stop: Handle = 0;
    // SAFETY: a live local for the new event.
    checked("svcCreateEvent", Failure::CameraFailed, unsafe { svcCreateEvent(&raw mut stop, RESET_STICKY) })?;
    let spare = (0..FRAMES).map(|_| Arc::from(vec![0; PIXELS])).collect();
    let state = State { stop: Some(stop), newest: None, spare, ended: None, is_stopping: false, is_over: false };
    let shared = Arc::new(Shared { state: Mutex::new(state), over: Condvar::new() });
    let transfer = vec![Block([0; BLOCK]); BLOCKS].into_boxed_slice();
    *RUNNING.locked() = Some(shared.clone());
    // Asked after `RUNNING` is set, which a late hook stops.
    if !LIFECYCLE.is_here() {
        shared.state.locked().ended = Some(Ended::Halted);
        drop(Over(&shared));
        return Ok(Box::new(Session { shared }));
    }
    let running = shared.clone();
    let job: thread::Job = Box::new(move || {
        crash::name_thread("camera");
        capture(&running, transfer);
    });
    if let Err(job) = thread::spawn(MAIN_CORE, PRIORITY, STACK_BYTES, job) {
        drop(job);
        drop(Over(&shared));
        return Err(Failure::NoThread.io(ErrorKind::Other));
    }
    Ok(Box::new(Session { shared }))
}

/// The screen's hold; dropping it stops the camera.
struct Session {
    shared: Arc<Shared>,
}

impl Camera for Session {
    fn newest(&self) -> Option<Picture> {
        self.shared.state.locked().newest.clone()
    }

    fn ended(&self) -> Option<Ended> {
        self.shared.state.locked().ended.clone()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.signal_stop();
    }
}

/// Runs the camera until stopped, then lets everything go.
fn capture(shared: &Arc<Shared>, transfer: Box<[Block]>) {
    let over = Over(shared);
    // Freed only once no transfer can write into it.
    let mut transfer = ManuallyDrop::new(transfer);
    let stop = shared.state.locked().stop.unwrap_or_default();
    let mut is_quiet = true;
    let ended = match run(shared, stop, &mut transfer, &mut is_quiet) {
        Ok(()) => Ended::Halted,
        Err(error) => Ended::Failed(Fault::from(&error)),
    };
    if is_quiet {
        drop(ManuallyDrop::into_inner(transfer));
    }
    shared.state.locked().ended = Some(ended);
    drop(over);
}

/// Marks the capture over, however its thread ends.
struct Over<'a>(&'a Arc<Shared>);

impl Drop for Over<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state.locked();
        if let Some(stop) = state.stop.take() {
            close(stop);
        }
        if state.ended.is_none() {
            state.ended = Some(Ended::Failed(Failure::CameraFailed.into()));
        }
        (state.newest, state.is_over) = (None, true);
        state.spare.clear();
        drop(state);
        self.0.over.notify_all();
        drop(RUNNING.locked().take_if(|running| Arc::ptr_eq(running, self.0)));
    }
}

/// Starts the camera, then hands over pictures until stopped.
fn run(shared: &Shared, stop: Handle, transfer: &mut [Block], is_quiet: &mut bool) -> io::Result<()> {
    if shared.is_stopping() {
        return Ok(());
    }
    let (outer, port, failed) = (u32::from(SELECT_OUT1), u32::from(PORT_CAM1), Failure::CameraFailed);
    let mut events = Events([stop, 0, 0]);
    // SAFETY: opens the camera service; `Service` closes it.
    checked("camInit", Failure::CameraUnavailable, unsafe { camInit() })?;
    let _service = Service;
    // SAFETY: plain numbers.
    checked("CAMU_SetSize", failed, unsafe { CAMU_SetSize(outer, SIZE_CTR_TOP_LCD, CONTEXT_A) })?;
    // SAFETY: plain numbers.
    checked("CAMU_SetOutputFormat", failed, unsafe { CAMU_SetOutputFormat(outer, OUTPUT_RGB_565, CONTEXT_A) })?;
    // SAFETY: plain numbers.
    checked("CAMU_SetFrameRate", failed, unsafe { CAMU_SetFrameRate(outer, FRAME_RATE_30) })?;
    // SAFETY: plain numbers.
    checked("CAMU_SetNoiseFilter", failed, unsafe { CAMU_SetNoiseFilter(outer, true) })?;
    // SAFETY: plain numbers.
    checked("CAMU_SetAutoExposure", failed, unsafe { CAMU_SetAutoExposure(outer, true) })?;
    // SAFETY: plain numbers.
    checked("CAMU_SetAutoWhiteBalance", failed, unsafe { CAMU_SetAutoWhiteBalance(outer, true) })?;
    // SAFETY: plain numbers; `Active` turns the camera off.
    checked("CAMU_Activate", failed, unsafe { CAMU_Activate(outer) })?;
    let _active = Active;
    let mut buffer_error: Handle = 0;
    // SAFETY: a live local for the event.
    let code = unsafe { CAMU_GetBufferErrorInterruptEvent(&raw mut buffer_error, port) };
    checked("CAMU_GetBufferErrorInterruptEvent", failed, code)?;
    events.0[BUFFER_ERROR] = buffer_error;
    // SAFETY: plain numbers.
    checked("CAMU_SetTrimming", failed, unsafe { CAMU_SetTrimming(port, true) })?;
    // SAFETY: plain numbers.
    let code = unsafe { CAMU_SetTrimmingParamsCenter(port, CAM_WIDTH, CAM_HEIGHT, CAM_WIDTH, CAM_HEIGHT) };
    checked("CAMU_SetTrimmingParamsCenter", failed, code)?;
    let mut unit = 0;
    // SAFETY: a live local for the size.
    checked("CAMU_GetMaxBytes", failed, unsafe { CAMU_GetMaxBytes(&raw mut unit, CAM_WIDTH, CAM_HEIGHT) })?;
    // SAFETY: plain numbers.
    checked("CAMU_SetTransferBytes", failed, unsafe { CAMU_SetTransferBytes(port, unit, CAM_WIDTH, CAM_HEIGHT) })?;
    if shared.is_stopping() {
        return Ok(());
    }
    // SAFETY: a plain port number.
    checked("CAMU_ClearBuffer", failed, unsafe { CAMU_ClearBuffer(port) })?;
    receive(&mut events, transfer, unit)?;
    // SAFETY: a plain port number; `Capturing` stops it.
    checked("CAMU_StartCapture", failed, unsafe { CAMU_StartCapture(port) })?;
    let _capturing = Capturing(is_quiet);
    let mut recoveries = Recoveries::default();
    loop {
        match wait(&events)? {
            STOP => return Ok(()),
            RECEIVED => {
                events.close(RECEIVED);
                publish(shared, transfer);
                recoveries.received();
                receive(&mut events, transfer, unit)?;
            }
            _ => {
                events.close(RECEIVED);
                if !recoveries.may_recover() {
                    return Err(Failure::CameraFrames.io(ErrorKind::Other));
                }
                // SAFETY: a plain port number.
                checked("CAMU_ClearBuffer", failed, unsafe { CAMU_ClearBuffer(port) })?;
                receive(&mut events, transfer, unit)?;
                // SAFETY: a plain port number.
                checked("CAMU_StartCapture", failed, unsafe { CAMU_StartCapture(port) })?;
            }
        }
    }
}

/// Asks for the next picture; the event fires once whole.
fn receive(events: &mut Events, transfer: &mut [Block], unit: u32) -> io::Result<()> {
    let (mut received, into) = (0, transfer.as_mut_ptr().cast::<c_void>());
    // SAFETY: `into` holds a whole picture and outlives every transfer.
    let code = unsafe { CAMU_SetReceiving(&raw mut received, into, u32::from(PORT_CAM1), FRAME_BYTES, unit as i16) };
    checked("CAMU_SetReceiving", Failure::CameraFailed, code)?;
    events.0[RECEIVED] = received;
    Ok(())
}

/// The event that came: stop, picture or buffer error.
fn wait(events: &Events) -> io::Result<usize> {
    let mut index = 0;
    let count = events.0.len() as i32;
    // SAFETY: open handles, their count, a live local index.
    let code = unsafe { svcWaitSynchronizationN(&raw mut index, events.0.as_ptr(), count, false, FOREVER) };
    checked("svcWaitSynchronizationN", Failure::CameraFailed, code)?;
    Ok(index as usize)
}

/// Copies the picture into a spare, which becomes the newest.
fn publish(shared: &Shared, transfer: &[Block]) {
    let free = {
        let mut state = shared.state.locked();
        let at = state.spare.iter_mut().position(|picture| Arc::get_mut(picture).is_some());
        at.map(|at| state.spare.swap_remove(at))
    };
    // Every picture is held elsewhere: this one is passed over.
    let Some(mut pixels) = free else { return };
    if let Some(rows) = Arc::get_mut(&mut pixels) {
        rows.as_chunks_mut::<BLOCK>().0.iter_mut().zip(transfer).for_each(|(row, block)| *row = block.0);
    }
    let mut state = shared.state.locked();
    let seq = state.newest.as_ref().map_or(0, |newest| newest.seq) + 1;
    if let Some(old) = state.newest.replace(Picture { seq, pixels }) {
        state.spare.push(old.pixels);
    }
}

/// A call's result, failing as `failure` with the call named.
fn checked(call: &str, failure: Failure, code: ctru_sys::Result) -> io::Result<()> {
    if code >= 0 {
        return Ok(());
    }
    let failure = if R_DESCRIPTION(code) == RD_BUSY { Failure::CameraBusy } else { failure };
    Err(failure.io_with(ErrorKind::Other, format!("{call} {}", detail(code))))
}

fn close(handle: Handle) {
    // SAFETY: an open handle this module owns, closed once.
    check(unsafe { svcCloseHandle(handle) }).ok();
}

/// The handles a capture waits on.
struct Events([Handle; 3]);

impl Events {
    fn close(&mut self, at: usize) {
        if self.0[at] != 0 {
            close(self.0[at]);
            self.0[at] = 0;
        }
    }
}

/// The stop event closes with the shared state.
impl Drop for Events {
    fn drop(&mut self) {
        self.close(RECEIVED);
        self.close(BUFFER_ERROR);
    }
}

/// The camera service, open until dropped.
struct Service;

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: ends the `camInit` that made this.
        unsafe { camExit() };
    }
}

/// The outer camera, on until dropped.
struct Active;

impl Drop for Active {
    fn drop(&mut self) {
        // SAFETY: a plain selection: no camera.
        check(unsafe { CAMU_Activate(u32::from(SELECT_NONE)) }).ok();
    }
}

/// Capture runs; dropping it stops and awaits the last transfer.
struct Capturing<'a>(&'a mut bool);

impl Drop for Capturing<'_> {
    fn drop(&mut self) {
        let port = u32::from(PORT_CAM1);
        // SAFETY: a plain port number.
        check(unsafe { CAMU_StopCapture(port) }).ok();
        let mut is_quiet = false;
        for _ in 0..BUSY_CHECKS {
            let mut busy = true;
            // SAFETY: a live local for the answer.
            if unsafe { CAMU_IsBusy(&raw mut busy, port) } < 0 {
                break;
            }
            if !busy {
                is_quiet = true;
                break;
            }
            // SAFETY: takes a plain duration.
            unsafe { svcSleepThread(BUSY_PAUSE_NS) };
        }
        // SAFETY: a plain port number.
        check(unsafe { CAMU_ClearBuffer(port) }).ok();
        *self.0 = is_quiet;
    }
}
