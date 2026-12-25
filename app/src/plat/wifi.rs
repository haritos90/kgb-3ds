//! The Wi-Fi connection.

use std::ffi::c_int;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};

use ctru_sys::{
    AC_AP_TYPE_ALL, ACU_ConnectAsync, ACU_CreateDefaultConfig, ACU_GetWifiStatus, ACU_SetAllowApType,
    ACU_SetNetworkArea, ACU_SetRequestEulaVersion, Handle, NDM_EXCLUSIVE_STATE_INFRASTRUCTURE,
    NDMU_EnterExclusiveState, NDMU_GetCurrentState, NDMU_GetExclusiveState, NDMU_GetScanInterval,
    NDMU_LeaveExclusiveState, NDMU_LockState, NDMU_QueryStatus, NDMU_UnlockState, NETOPT_DNS_TABLE, RESET_STICKY,
    SOCU_GetNetworkOpt, acuConfig, osGetWifiStrength, svcCloseHandle, svcCreateEvent, svcWaitSynchronization,
};
use server::net::dns;
use server::platform::{Hold, Radio};

use super::result::answered;
use crate::platform::{Answer, Relay};

/// The only level `SOCU_GetNetworkOpt` takes.
pub(super) const CONFIG_LEVEL: c_int = libc::SOL_CONFIG as c_int;
/// The network area the connection asks for.
const NETWORK_AREA: u8 = 2;
/// The DNS table as the socket service returns it.
const DNS_TABLE_WORDS: usize = 84;

pub fn ip() -> String {
    // SAFETY: reads the socket service's address; takes nothing.
    let raw = unsafe { libc::gethostid() } as u32;
    if raw == 0 { String::new() } else { Ipv4Addr::from(raw.to_ne_bytes()).to_string() }
}

/// The signal in bars, from the shared system page.
pub fn wifi_bars() -> u8 {
    // SAFETY: reads the shared system page; takes nothing.
    unsafe { osGetWifiStrength() }
}

static AC_EVENT: AtomicU32 = AtomicU32::new(0);

/// Asks the system to join Wi-Fi.
pub fn connect_wifi() {
    if AC_EVENT.load(Ordering::Relaxed) != 0 {
        return;
    }
    let mut event: Handle = 0;
    // SAFETY: the handle slot is a live local.
    if unsafe { svcCreateEvent(&raw mut event, RESET_STICKY) } < 0 {
        return;
    }
    let mut config = acuConfig::default();
    // SAFETY: `config` is a live local.
    let made = unsafe { ACU_CreateDefaultConfig(&raw mut config) } >= 0;
    // SAFETY: `config` is a live local.
    let made = made && unsafe { ACU_SetNetworkArea(&raw mut config, NETWORK_AREA) } >= 0;
    // SAFETY: `config` is a live local.
    let made = made && unsafe { ACU_SetAllowApType(&raw mut config, AC_AP_TYPE_ALL as u8) } >= 0;
    // SAFETY: `config` is a live local.
    let made = made && unsafe { ACU_SetRequestEulaVersion(&raw mut config) } >= 0;
    // SAFETY: `config` is live; `event` is the open event.
    let ok = made && unsafe { ACU_ConnectAsync(&raw const config, event) } >= 0;
    if ok {
        AC_EVENT.store(event, Ordering::Relaxed);
    } else {
        // SAFETY: closes the event this made.
        let _ = unsafe { svcCloseHandle(event) };
    }
}

pub fn is_wifi_up() -> bool {
    let event = AC_EVENT.load(Ordering::Relaxed);
    if event != 0 {
        // SAFETY: the open event; a zero wait returns at once.
        let code = unsafe { svcWaitSynchronization(event, 0) };
        // A positive result is the timeout: still connecting.
        if code <= 0 {
            // SAFETY: closes the finished event, once.
            let _ = unsafe { svcCloseHandle(event) };
            AC_EVENT.store(0, Ordering::Relaxed);
        }
    }
    let mut status: u32 = 0;
    // SAFETY: the pointer is to a live local.
    let code = unsafe { ACU_GetWifiStatus(&raw mut status) };
    code >= 0 && status != 0
}

/// Whether the radio is held; any thread may change it.
static HOLD: Relay<bool> = Relay::new(false);
/// The result that last refused the radio; zero for none.
static REFUSAL: AtomicI32 = AtomicI32::new(0);

/// Keeps StreetPass and SpotPass off Wi-Fi.
pub fn stay_connected(is_on: bool) {
    HOLD.want(is_on);
    send_hold();
}

/// Lets the radio go for good, whoever asks later.
pub fn let_go() {
    HOLD.settle(false);
    send_hold();
}

fn send_hold() {
    HOLD.send(|is_on| {
        let answer = hold(is_on);
        REFUSAL.store(answer.err().unwrap_or(0), Ordering::Relaxed);
        answer
    });
}

fn hold(is_on: bool) -> Answer {
    if is_on {
        // SAFETY: takes a plain state.
        answered(unsafe { NDMU_EnterExclusiveState(NDM_EXCLUSIVE_STATE_INFRASTRUCTURE) })?;
        // SAFETY: takes nothing.
        answered(unsafe { NDMU_LockState() }).inspect_err(|_| {
            // SAFETY: leaves the state entered above.
            let _ = unsafe { NDMU_LeaveExclusiveState() };
        })
    } else {
        // SAFETY: undoes the lock taken when connecting.
        let _ = unsafe { NDMU_UnlockState() };
        // SAFETY: leaves the state entered when connecting.
        let _ = unsafe { NDMU_LeaveExclusiveState() };
        Ok(())
    }
}

/// The services NDM answers for, by its numbers.
const SERVICES: [u8; 4] = [0, 1, 2, 3];

/// How one background service is doing; none when untold.
fn service_activity(service: u8) -> Option<u8> {
    let mut activity = 0;
    // SAFETY: a plain number and a live local.
    let code = unsafe { NDMU_QueryStatus(service, &raw mut activity) };
    (code >= 0).then_some(activity)
}

/// Who uses the radio now, as the system tells.
pub fn radio() -> Radio {
    let hold = match (HOLD.sent(), REFUSAL.load(Ordering::Relaxed)) {
        (true, _) => Hold::Held,
        (false, 0) => Hold::Off,
        (false, code) => Hold::Refused(code),
    };
    let (mut exclusive, mut state, mut scan_interval) = (0, 0, 0);
    // SAFETY: the pointer is to a live local.
    let exclusive = (unsafe { NDMU_GetExclusiveState(&raw mut exclusive) } >= 0).then_some(exclusive);
    // SAFETY: the pointer is to a live local.
    let state = (unsafe { NDMU_GetCurrentState(&raw mut state) } >= 0).then_some(state);
    // SAFETY: the pointer is to a live local.
    let scan_interval = (unsafe { NDMU_GetScanInterval(&raw mut scan_interval) } >= 0).then_some(scan_interval);
    Radio { hold, exclusive, state, services: SERVICES.map(service_activity), scan_interval }
}

/// The console's DNS servers, from the socket service.
pub fn dns_servers() -> Vec<SocketAddrV4> {
    // Words keep the entries' alignment.
    let mut table = [0u32; DNS_TABLE_WORDS];
    let mut size = size_of_val(&table) as libc::socklen_t;
    // SAFETY: `table` holds `size` bytes; both are live.
    let code = unsafe { SOCU_GetNetworkOpt(CONFIG_LEVEL, NETOPT_DNS_TABLE, table.as_mut_ptr().cast(), &raw mut size) };
    if code != 0 {
        return Vec::new();
    }
    let bytes: Vec<u8> = table.iter().flat_map(|word| word.to_ne_bytes()).take(size as usize).collect();
    dns::servers(&bytes).into_iter().map(|server| SocketAddrV4::new(server, dns::PORT)).collect()
}
