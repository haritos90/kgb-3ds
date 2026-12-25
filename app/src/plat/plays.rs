//! The console's play history, a chunk at a time.

use std::io;
use std::sync::Mutex;

use ctru_sys::{
    PTMPLAYS_GetPlayHistory, PTMPLAYS_GetPlayHistorySize, PTMPLAYS_GetPlayHistoryStart, PtmPlayEvent, ptmPlaysExit,
    ptmPlaysInit,
};
use server::lock::LockExt;
use server::platform::{PlayEvent, PlayKind};
use server::titles::play_time::{self, CHUNK_EVENTS};

use super::result::check;

/// One play history reading at a time.
static READING: Mutex<()> = Mutex::new(());

fn event(raw: &PtmPlayEvent) -> PlayEvent {
    PlayEvent {
        title: u64::from(raw.tidHigh) << 32 | u64::from(raw.tidLow),
        kind: PlayKind::from_code(raw.type_()),
        minutes: raw.minutesSince2000(),
    }
}

/// Hands over each event, oldest first, until a short read.
fn read(each: &mut dyn FnMut(PlayEvent)) -> io::Result<()> {
    let (mut start, mut length) = (0, 0);
    // SAFETY: the pointer is to a live local.
    check(unsafe { PTMPLAYS_GetPlayHistoryStart(&raw mut start) })?;
    // SAFETY: the pointer is to a live local.
    check(unsafe { PTMPLAYS_GetPlayHistorySize(&raw mut length) })?;
    let mut events = vec![PtmPlayEvent::default(); CHUNK_EVENTS as usize];
    for chunk in play_time::chunks(start, length) {
        let (at, count) = (chunk.at as i32, chunk.count as i32);
        let mut end = 0;
        // SAFETY: `events` holds a chunk; `end` is a live local.
        check(unsafe { PTMPLAYS_GetPlayHistory(&raw mut end, events.as_mut_ptr(), at, count) })?;
        let read = chunk.read(end);
        events[..read as usize].iter().map(event).for_each(&mut *each);
        if read < chunk.count {
            break;
        }
    }
    Ok(())
}

/// Opens the play history service for one reading.
pub fn history(each: &mut dyn FnMut(PlayEvent)) -> io::Result<()> {
    let _reading = READING.locked();
    // SAFETY: opens a counted session.
    check(unsafe { ptmPlaysInit() })?;
    let read = read(each);
    // SAFETY: closes the session `ptmPlaysInit` opened.
    unsafe { ptmPlaysExit() };
    read
}
