//! Power actions, the backlight and the applet hook.

use std::ffi::c_void;
use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::time::Duration;

use ctru::services::apt::{Apt, Chainloader};
use ctru::services::ptm::sysm::PTMSysM;
use ctru_sys::{
    APT_DoApplicationJump, APT_HardwareResetAsync, APT_HookType, APT_PrepareToDoApplicationJump, APTHOOK_ONEXIT,
    APTHOOK_ONRESTORE, APTHOOK_ONSLEEP, APTHOOK_ONSUSPEND, APTHOOK_ONWAKEUP, GSPLCD_PowerOffBacklight,
    GSPLCD_PowerOnBacklight, GSPLCD_SCREEN_BOTH, aptCheckHomePressRejected, aptHandleSleep, aptHook, aptHookCookie,
    aptSetChainloader, aptSetChainloaderArgs, aptShouldClose, aptShouldJumpToHome, aptUnhook, gspLcdExit, gspLcdInit,
    osSetSpeedupEnable, srvPublishToSubscriber,
};
use server::lock::LockExt;
use server::platform::{HMAC_BYTES, Handoff, Media, PARAMETER_BYTES, Power};

use super::Plat;
use super::am;
use super::bare;
use super::camera;
use super::clock::system_time;
use super::info::relaunches;
use super::led;
use super::linear;
use super::motion;
use super::result::{answered, check, error};
use super::sound;
use super::wifi;
use crate::crash;
use crate::platform::{Answer, Away, Backlight, Behind, HomeDoor, Relay, Task};

const POWER_OFF_NOTIFICATION: u32 = 0x203;
/// The CPU clock at normal and full speed.
const NORMAL_MHZ: u32 = 268;
const FULL_MHZ: u32 = 804;

/// Runs a power action once the app has shut down.
pub fn perform(apt: &Apt, action: &Power) -> io::Result<()> {
    match action {
        Power::Launch(id, media) => launch(*id, *media, None),
        Power::LaunchWith(id, media, handoff) => launch(*id, *media, Some(handoff)),
        Power::Restart | Power::Chainload => {
            Chainloader::new(apt).set_to_self();
            Ok(())
        }
        Power::Reboot => {
            if PTMSysM::new().and_then(|sysm| sysm.request_reboot(Duration::ZERO)).is_ok() {
                return Ok(());
            }
            // SAFETY: takes nothing.
            check(unsafe { APT_HardwareResetAsync() })
        }
        Power::Off => {
            if PTMSysM::new().and_then(|sysm| sysm.request_shutdown(Duration::ZERO)).is_ok() {
                return Ok(());
            }
            // SAFETY: takes plain numbers.
            check(unsafe { srvPublishToSubscriber(POWER_OFF_NOTIFICATION, 0) })
        }
    }
}

/// Starts title `id`, handing it `handoff`; zeros without one.
fn launch(id: u64, media: Media, handoff: Option<&Handoff>) -> io::Result<()> {
    let media = am::mediatype(media);
    let (mut parameter, mut hmac) = ([0u8; PARAMETER_BYTES], [0u8; HMAC_BYTES]);
    if let Some(handoff) = handoff {
        let held = handoff.parameter.len().min(PARAMETER_BYTES);
        parameter[..held].copy_from_slice(&handoff.parameter[..held]);
        hmac = handoff.hmac;
    }
    // Old hax ignores the chainloader: jump directly.
    if !relaunches() {
        // SAFETY: takes plain numbers.
        unsafe { aptSetChainloader(id, media) };
        // SAFETY: two live buffers of the sizes the call copies.
        unsafe { aptSetChainloaderArgs(parameter.as_ptr().cast(), parameter.len(), hmac.as_ptr().cast()) };
        return Ok(());
    }
    // SAFETY: takes plain numbers.
    check(unsafe { APT_PrepareToDoApplicationJump(0, id, media) })?;
    // SAFETY: two live buffers of the sizes the call reads.
    check(unsafe { APT_DoApplicationJump(parameter.as_ptr().cast(), parameter.len(), hmac.as_ptr().cast()) })
}

/// Held by installs; the main loop answers for it.
pub static HOME: HomeDoor = HomeDoor::open();

/// The standing thread sends it; the hooks may too.
static BACKLIGHT: Backlight = Backlight::lit();

static RESUMED: AtomicBool = AtomicBool::new(false);

static AWAY: Mutex<Away> = Mutex::new(Away::NEVER);

static WOKE: AtomicBool = AtomicBool::new(false);

/// The hook's list entry; libctru keeps it.
static HOOK: AtomicPtr<aptHookCookie> = AtomicPtr::new(std::ptr::null_mut());

/// Serializes `gspLcdInit` and `gspLcdExit` across threads.
static LCD: Mutex<()> = Mutex::new(());

/// Runs `call` with gsp::Lcd open, and closes it.
pub(super) fn with_lcd<T>(call: impl FnOnce() -> T) -> Result<T, i32> {
    let _guard = LCD.locked();
    // SAFETY: opens gsp::Lcd, closed below.
    answered(unsafe { gspLcdInit() })?;
    let done = call();
    // SAFETY: closes the session opened above.
    unsafe { gspLcdExit() };
    Ok(done)
}

/// Opens gsp::Lcd only for the call.
fn light(is_on: bool) -> Answer {
    let both = u32::from(GSPLCD_SCREEN_BOTH);
    let code = with_lcd(|| {
        if is_on {
            // SAFETY: the open session and a plain screen mask.
            unsafe { GSPLCD_PowerOnBacklight(both) }
        } else {
            // SAFETY: the open session and a plain screen mask.
            unsafe { GSPLCD_PowerOffBacklight(both) }
        }
    })?;
    answered(code)
}

/// Lights the screens before the first frame; false if refused.
pub fn light_at_start() -> bool {
    BACKLIGHT.order(true);
    BACKLIGHT.send(light);
    BACKLIGHT.take_answer() == Some(Ok(()))
}

/// The keyboard had the screens, not HOME or sleep.
pub(super) fn note_typing() {
    AWAY.locked().typed();
}

/// The HOME menu and sleep need the screens lit.
extern "C" fn on_apt(hook: APT_HookType, _: *mut c_void) {
    if hook == APTHOOK_ONRESTORE || hook == APTHOOK_ONWAKEUP {
        RESUMED.store(true, Ordering::Relaxed);
        camera::resume();
    }
    if hook == APTHOOK_ONWAKEUP {
        WOKE.store(true, Ordering::Relaxed);
    }
    // Nothing stays on through HOME, sleep or exit.
    if matches!(hook, APTHOOK_ONSUSPEND | APTHOOK_ONSLEEP | APTHOOK_ONEXIT) {
        motion::set(false);
        led::clear();
        camera::suspend();
    }
    // HOME and sleep pause sound immediately.
    if matches!(hook, APTHOOK_ONSUSPEND | APTHOOK_ONSLEEP) {
        sound::suspend();
        AWAY.locked().left(system_time());
    }
    match hook {
        APTHOOK_ONSUSPEND | APTHOOK_ONSLEEP | APTHOOK_ONEXIT => BACKLIGHT.cover(light),
        // Waking lights the screens; the loop keeps them lit.
        APTHOOK_ONRESTORE => BACKLIGHT.uncover(light),
        _ => {}
    }
}

/// Whether a New 3DS runs at full speed.
static FULL_SPEED: Relay<bool> = Relay::new(false);

/// Full speed before the first frame.
pub fn speed_up_at_start() {
    FULL_SPEED.want(true);
    send_speed();
}

impl Plat {
    /// Orders both backlights on or off.
    pub fn order_light(&self, is_on: bool) {
        BACKLIGHT.order(is_on);
        self.standing.order(Task::Light);
    }

    /// Orders full or normal speed; a repeat asks nothing.
    pub fn order_speed(&self, is_full: bool) {
        if FULL_SPEED.want(is_full) {
            self.standing.order(Task::Speed);
        }
    }
}

/// How the newest order of the backlight ended, told once.
pub fn take_light_answer() -> Option<io::Result<()>> {
    BACKLIGHT.take_answer().map(|answer| answer.map_err(error))
}

/// Sends the ordered backlight.
pub(super) fn send_light() {
    BACKLIGHT.send(light);
}

/// Sends the ordered speed.
pub(super) fn send_speed() {
    FULL_SPEED.send(|is_on| {
        // SAFETY: takes a plain flag.
        unsafe { osSetSpeedupEnable(is_on) };
        Ok(())
    });
}

/// The CPU clock now, in MHz.
pub fn clock_mhz(is_new_3ds: bool) -> u32 {
    if is_new_3ds && FULL_SPEED.sent() { FULL_MHZ } else { NORMAL_MHZ }
}

/// How long something else had the screens, told once.
pub fn take_resumed() -> Option<(Duration, Behind)> {
    // Not the system tick, which may stop in sleep.
    RESUMED.swap(false, Ordering::Relaxed).then(|| {
        // Not from the hook, which runs before the DSP wakes.
        sound::resume();
        AWAY.locked().told(system_time())
    })
}

/// True once after the console woke from sleep.
pub fn take_woke() -> bool {
    WOKE.swap(false, Ordering::Relaxed)
}

/// Sleeps if the system asked for it; returns awake.
pub fn sleep_when_asked() {
    // SAFETY: takes nothing.
    unsafe { aptHandleSleep() };
}

/// Whether HOME or POWER asks for the HOME Menu.
pub fn is_home_asked() -> bool {
    // SAFETY: reads libctru's flags; takes nothing.
    unsafe { aptShouldJumpToHome() }
}

/// Whether HOME was pressed while not allowed; told once.
pub fn take_home_rejected() -> bool {
    // SAFETY: reads and clears one flag of libctru's.
    unsafe { aptCheckHomePressRejected() }
}

/// Whether the system ordered the app to close.
pub fn is_close_ordered() -> bool {
    // SAFETY: reads libctru's flags; takes nothing.
    unsafe { aptShouldClose() }
}

pub fn hook_apt() {
    let entry = Box::into_raw(Box::new(aptHookCookie::default()));
    // SAFETY: `entry` lives on, as libctru keeps it until `release`.
    unsafe { aptHook(entry, Some(on_apt), std::ptr::null_mut()) };
    HOOK.store(entry, Ordering::Release);
}

/// Restores the screens and Wi-Fi state before exit.
pub fn release() {
    let entry = HOOK.swap(std::ptr::null_mut(), Ordering::AcqRel);
    if !entry.is_null() {
        // SAFETY: the entry `hook_apt` registered, unhooked once.
        unsafe { aptUnhook(entry) };
    }
    motion::set(false);
    camera::suspend();
    BACKLIGHT.clear(light);
    send_speed();
    led::clear();
    wifi::let_go();
}

/// Leaves the console as found, however the app ends.
pub struct Held;

impl Drop for Held {
    fn drop(&mut self) {
        release();
        linear::close();
    }
}

/// Set once the screen thread panicked, which ends the app.
static ENDING: AtomicBool = AtomicBool::new(false);

pub fn is_ending() -> bool {
    ENDING.load(Ordering::Acquire)
}

/// Keeps every panic; the screen thread's shows, on lit screens.
pub fn hook_panics() {
    crash::name_thread(crash::SCREEN);
    ctru::set_panic_hook(true);
    let applet = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        crash::keep(info, &ENDING, bare::rest, bare::add_panic);
        if crash::is_screen() {
            camera::suspend();
            BACKLIGHT.clear(light);
            led::clear();
            applet(info);
        }
    }));
}
