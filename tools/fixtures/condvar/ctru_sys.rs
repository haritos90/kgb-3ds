//! What the thread library takes from libctru; each call is written down.

use std::cell::{Cell, RefCell};

pub type ArbitrationType = u8;
pub type Result = i32;
pub type LightLock = i32;
#[repr(C)]
pub struct RecursiveLock {
    lock: LightLock,
    tag: u32,
    counter: u32,
}

pub const ARBITRATION_SIGNAL: ArbitrationType = 0;
pub const ARBITRATION_WAIT_IF_LESS_THAN: ArbitrationType = 1;
pub const ARBITRATION_WAIT_IF_LESS_THAN_TIMEOUT: ArbitrationType = 3;
pub const ARBITRATION_SIGNAL_ALL: i32 = -1;
pub const RD_TIMEOUT: i32 = 1022;

/// More calls than any test makes.
const ENDLESS: usize = 20;

thread_local! {
    static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// What a wait answers, and the microseconds it takes.
    pub static WAIT: Cell<(Result, i64)> = const { Cell::new((0, 0)) };
    /// What a try of a mutex answers.
    pub static TRY: Cell<i32> = const { Cell::new(0) };
}

fn note(call: String) {
    CALLS.with_borrow_mut(|calls| {
        calls.push(call);
        assert!(calls.len() < ENDLESS, "it waits for ever: {calls:?}");
    });
}

/// The calls since the last look.
pub fn calls() -> Vec<String> {
    CALLS.take()
}

pub fn R_DESCRIPTION(result: Result) -> u16 {
    (result & 0x3FF) as u16
}

pub fn R_FAILED(result: Result) -> bool {
    result < 0
}

macro_rules! noted {
    ($($name:ident($lock:ty);)*) => {
        $(
            pub unsafe fn $name(_lock: *mut $lock) {
                note(stringify!($name).into());
            }
        )*
    };
}

noted! {
    LightLock_Init(LightLock);
    LightLock_Lock(LightLock);
    LightLock_Unlock(LightLock);
    RecursiveLock_Init(RecursiveLock);
    RecursiveLock_Lock(RecursiveLock);
    RecursiveLock_Unlock(RecursiveLock);
}

pub unsafe fn LightLock_TryLock(_lock: *mut LightLock) -> i32 {
    TRY.get()
}

pub unsafe fn RecursiveLock_TryLock(_lock: *mut RecursiveLock) -> i32 {
    TRY.get()
}

fn wait() -> Result {
    let (result, takes) = WAIT.get();
    libc::CLOCK.set(libc::CLOCK.get() + takes);
    result
}

pub unsafe fn syncArbitrateAddress(word: *mut i32, kind: ArbitrationType, value: i32) -> Result {
    if kind == ARBITRATION_SIGNAL {
        note(format!("signal {value} at {}", *word));
        return 0;
    }
    assert_eq!(kind, ARBITRATION_WAIT_IF_LESS_THAN);
    note(format!("sleep below {value} at {}", *word));
    wait()
}

pub unsafe fn syncArbitrateAddressWithTimeout(
    word: *mut i32,
    kind: ArbitrationType,
    value: i32,
    nanoseconds: i64,
) -> Result {
    assert_eq!(kind, ARBITRATION_WAIT_IF_LESS_THAN_TIMEOUT);
    note(format!("sleep below {value} at {} for {nanoseconds}", *word));
    wait()
}

pub unsafe fn svcSleepThread(nanoseconds: i64) {
    note(format!("rest {nanoseconds}"));
}
