//! Both clocks, through ptm and cfg.

use std::io;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use ctru::services::ptm::sysm::PTMSysM;
use ctru_sys::{
    CFG_GetConfigInfoBlk4, CFG_SetConfigInfoBlk4, CFG_UpdateConfigSavegame, PTMSETS_SetSystemTime, PTMSYSM_GetRtcTime,
    PTMSYSM_SetRtcTime, PTMSYSM_SetUserTime, osGetTime, ptmSetsExit, ptmSetsInit,
};
use server::clock::{self, Change, Reading};
use server::lock::LockExt;

use super::result::{check, from_ctru};
use crate::platform::Failed;

/// Config blocks: the user time offset and the system time's.
const USER_TIME_OFFSET: u32 = 0x30001;
const SYSTEM_TIME_OFFSET: u32 = 0x30002;
const OFFSET_BYTES: u32 = 8;

/// libctru counts ptm sessions unlocked: one thread at a time.
static SESSIONS: Mutex<()> = Mutex::new(());

/// The system time HOME shows.
pub fn system_time() -> i64 {
    // SAFETY: reads the shared clock page; takes nothing.
    clock::from_1900(unsafe { osGetTime() })
}

/// A ptm:sysm session, closed on drop.
fn sysm() -> io::Result<PTMSysM> {
    PTMSysM::new().map_err(from_ctru)
}

/// A ptm:sets session, closed on drop.
struct Sets;

impl Sets {
    fn open() -> io::Result<Sets> {
        // SAFETY: a counted session; `drop` closes it.
        check(unsafe { ptmSetsInit() })?;
        Ok(Sets)
    }
}

impl Drop for Sets {
    fn drop(&mut self) {
        // SAFETY: closes the session `open` counted.
        unsafe { ptmSetsExit() };
    }
}

/// The stored user offset, when cfg tells it.
fn stored_offset() -> Option<i64> {
    let mut milliseconds: i64 = 0;
    // SAFETY: eight bytes into a live `i64`.
    let code = unsafe { CFG_GetConfigInfoBlk4(OFFSET_BYTES, USER_TIME_OFFSET, (&raw mut milliseconds).cast()) };
    (code >= 0).then_some(milliseconds)
}

/// Both clocks now.
pub fn read() -> io::Result<Reading> {
    let _one = SESSIONS.locked();
    let _session = sysm()?;
    let mut hardware: i64 = 0;
    // SAFETY: the pointer is to a live local.
    check(unsafe { PTMSYSM_GetRtcTime(&raw mut hardware) })?;
    Ok(Reading::new(system_time(), hardware, stored_offset()))
}

fn called(call: &'static str, code: ctru_sys::Result) -> Result<(), Failed> {
    check(code).map_err(|error| Failed { call, error })
}

fn opened<T>(call: &'static str, session: io::Result<T>) -> Result<T, Failed> {
    session.map_err(|error| Failed { call, error })
}

/// The user time: ptm:sysm keeps it, ptm:sets records it.
fn set_user_time(milliseconds: i64) -> Result<(), Failed> {
    let _one = SESSIONS.locked();
    let (_sysm, _sets) = (opened("ptm:sysm", sysm())?, opened("ptm:sets", Sets::open())?);
    // SAFETY: takes a plain number.
    called("PTMSYSM_SetUserTime", unsafe { PTMSYSM_SetUserTime(milliseconds) })?;
    // SAFETY: takes a plain number.
    called("PTMSETS_SetSystemTime", unsafe { PTMSETS_SetSystemTime(milliseconds) })
}

/// The hardware clock, written as its next whole second begins.
fn set_hardware(milliseconds: i64) -> Result<(), Failed> {
    let aligned = clock::whole_second(milliseconds);
    std::thread::sleep(Duration::from_millis(aligned.wait_ms));
    let _one = SESSIONS.locked();
    let _sysm = opened("ptm:sysm", sysm())?;
    // SAFETY: takes a plain number.
    called("PTMSYSM_SetRtcTime", unsafe { PTMSYSM_SetRtcTime(aligned.at) })
}

/// Both stored offsets to 0, then the config saved.
fn clear_offset() -> Result<(), Failed> {
    let zero: i64 = 0;
    for block in [USER_TIME_OFFSET, SYSTEM_TIME_OFFSET] {
        // SAFETY: eight bytes from a live `i64`.
        called("CFG_SetConfigInfoBlk4", unsafe {
            CFG_SetConfigInfoBlk4(OFFSET_BYTES, block, (&raw const zero).cast())
        })?;
    }
    // SAFETY: takes nothing.
    called("CFG_UpdateConfigSavegame", unsafe { CFG_UpdateConfigSavegame() })
}

/// Makes `changes`, planned at `planned`, in their order.
pub fn apply(changes: &[Change], planned: Instant) -> Result<(), Failed> {
    for change in changes {
        match change.after(planned.elapsed().as_millis() as i64) {
            Change::UserTime(milliseconds) => set_user_time(milliseconds)?,
            Change::Hardware(milliseconds) => set_hardware(milliseconds)?,
            Change::ClearOffset => clear_offset()?,
        }
    }
    Ok(())
}
