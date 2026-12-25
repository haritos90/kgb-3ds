//! The console's system library; one C call per block.
#![deny(clippy::multiple_unsafe_ops_per_block)]
#![deny(clippy::undocumented_unsafe_blocks)]

pub mod am;
mod camera;
pub mod card;
pub mod certs;
pub mod clock;
mod content;
mod contract;
pub mod diag;
mod exit;
mod font;
pub mod fs;
pub mod http;
mod info;
mod keys;
mod led;
mod linear;
pub mod live;
mod load;
mod loader;
mod motion;
mod platform;
mod plays;
mod poll;
mod power;
mod pxi;
mod result;
mod save;
pub mod screen;
mod sockets;
mod sound;
pub mod thread;
pub mod tickets;
mod titles;
mod wifi;

use ctru::services::cfgu::Cfgu;
use ctru::services::ps::Ps;
use ctru_sys::{
    AM_InitializeExternalTitleDatabase, AM_QueryAvailableExternalTitleDatabase, APT_CheckNew3DS, APT_GetProgramID,
    CFGU_GetSystemModel, CFGU_SecureInfoGetRegion, SYSTEM_MEDIATYPE_CTR_NAND, acInit, amInit, envIsHomebrew,
    mcuHwcInit, ndmuInit, ptmSysmInit, ptmuInit,
};
use server::battery::capacity_mah;
use server::failure::Failure;
use server::lock::LockExt;
use server::net::panic_text;
use server::platform::{MEASURED_IO, Media, PlayEvent, Power, Role, Space, Threads, Ticket, Worker};
use server::pump::Budget;
use server::state::Note;
use server::time::Formats;
use server::titles::listing::Listing;
use std::ffi::c_int;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use ui::Label;

use crate::platform::{Standing, StatusSampler, StatusSnapshot, Task, Wants};

pub use exit::Leaving;
pub use info::relaunches;
use info::{MODELS, battery, battery_heat, config_byte, default_formats, firmware, is_lid_open, luma, twl_space};
pub use keys::{buttons, keys_repeating, repeat_keys};
use power::clock_mhz;
pub use power::{
    HOME, Held, hook_apt, hook_panics, is_close_ordered, is_home_asked, light_at_start, perform, release,
    sleep_when_asked, speed_up_at_start, take_home_rejected, take_light_answer, take_resumed, take_woke,
};
use result::{check, from_ctru};
pub use sockets::Service as SocketService;
pub use sound::{close as close_sound, has_headphones, take_held as take_sound_held};

use titles::{Feed, Restart, SharedStage, Tracked};
use wifi::{dns_servers, ip, wifi_bars};

/// Threads use the New 3DS core while it has room.
const NEW_3DS_CORE: c_int = 2;
const MAIN_CORE: c_int = 0;
/// Horizon OS userland thread priority bounds.
const USER_PRIORITY_MIN: c_int = 0x18;
const USER_PRIORITY_MAX: c_int = 0x3F;
/// Priorities on the main core and the New 3DS core.
const MAIN_CORE_PRIORITY: c_int = 0x2C;
const NEW_3DS_CORE_PRIORITY: c_int = 0x1A;
const NEW_3DS_SERVICE_PRIORITY: c_int = NEW_3DS_CORE_PRIORITY + 1;
/// Just below the screen thread's 0x30: frames come first.
const MAIN_CORE_JOB_PRIORITY: c_int = 0x31;
/// Songs on Core 2: above net and service workers.
const NEW_3DS_SOUND_PRIORITY: c_int = 0x18;
/// Songs on Core 0: above network and screen threads.
const SOUND_PRIORITY: c_int = 0x2A;
/// Just above the screen thread: an order runs at once.
const STANDING_PRIORITY: c_int = 0x2F;
const _: () = {
    let priorities = [
        NEW_3DS_SOUND_PRIORITY,
        NEW_3DS_CORE_PRIORITY,
        NEW_3DS_SERVICE_PRIORITY,
        SOUND_PRIORITY,
        MAIN_CORE_PRIORITY,
        MAIN_CORE_JOB_PRIORITY,
        STANDING_PRIORITY,
    ];
    let mut index = 0;
    while index < priorities.len() {
        assert!(priorities[index] >= USER_PRIORITY_MIN && priorities[index] <= USER_PRIORITY_MAX);
        index += 1;
    }
    assert!(NEW_3DS_SOUND_PRIORITY < NEW_3DS_CORE_PRIORITY);
    assert!(NEW_3DS_CORE_PRIORITY < NEW_3DS_SERVICE_PRIORITY);
    assert!(SOUND_PRIORITY < MAIN_CORE_PRIORITY);
};
/// Stack sizes by thread role.
const LISTEN_STACK_BYTES: usize = 0x8000;
const NET_STACK_BYTES: usize = 0x10000;
const IO_STACK_BYTES: usize = 0x10000;
const SERVICE_STACK_BYTES: usize = 0x20000;
const SOUND_STACK_BYTES: usize = 0x20000;
const STANDING_STACK_BYTES: usize = 0x2000;
/// Linear memory: 1 MiB of frame buffers, 2 MiB primed.
const LINEAR_HEAP_BYTES: u32 = 0x40_0000;

/// The main thread's stack, which libctru sizes from this symbol.
#[unsafe(no_mangle)]
static __stacksize__: usize = 0x40000;

/// The normal heap gets all memory beyond this.
#[unsafe(no_mangle)]
static __ctru_linear_heap_size: u32 = LINEAR_HEAP_BYTES;

pub struct Plat {
    pub is_new_3ds: bool,
    core: AtomicI32,
    placed: AtomicBool,
    model: Label,
    region: Option<u8>,
    /// The model's nominal battery.
    battery_mah: u32,
    firmware: String,
    has_mcu: bool,
    /// Random numbers, when ps:ps opened.
    ps: Option<Ps>,
    /// Open for the console's settings.
    _cfgu: Option<Cfgu>,
    own: Option<(u64, Media)>,
    names: Arc<am::Names>,
    poller: Arc<poll::Poller>,
    power: Pending,
    /// Services that failed to start, for the log.
    pub problems: Vec<Note>,
    /// The installed titles, read in stages.
    titles: Arc<Listing>,
    /// What starts their reader; none before the app starts.
    feed: Mutex<Option<Feed>>,
    notes: Notes,
    pacing: sockets::Pacing,
    buffers: sockets::Buffers,
    /// The room uploads share, sized from the heap.
    budget: Arc<Budget>,
    relisten: AtomicBool,
    /// A view wants verbose lines: requests and scans are noted.
    is_verbose: AtomicBool,
    stage: Arc<SharedStage>,
    /// Set at the first failed draw; no secrets after it.
    is_random_failing: AtomicBool,
    card: Arc<crate::platform::CardWatcher>,
    default_formats: Formats,
    status: Arc<StatusSampler>,
    standing: Arc<Standing>,
}

/// Room on the console's NAND.
pub fn nand_space() -> Option<Space> {
    fs::archive_space(SYSTEM_MEDIATYPE_CTR_NAND).ok()
}

/// Keeps `outcome`'s value; a failure becomes a startup problem.
fn noted<T>(problems: &mut Vec<Note>, what: Label, outcome: io::Result<T>) -> Option<T> {
    let note = |error: &io::Error| Note::service_unavailable(what, error);
    outcome.inspect_err(|error| problems.push(note(error))).ok()
}

/// Opens a service; a failure becomes a startup problem.
fn open_service(problems: &mut Vec<Note>, what: Label, init: unsafe extern "C" fn() -> ctru_sys::Result) -> bool {
    // SAFETY: `init` opens a counted session and takes nothing.
    noted(problems, what, check(unsafe { init() })).is_some()
}

/// Shows the LED, then reads Wi-Fi, the address and power.
fn read_status(wants: Wants, connects: bool, prior: &StatusSnapshot, has_mcu: bool) -> StatusSnapshot {
    led::follow(has_mcu);
    wifi::stay_connected(wants.stays_connected);
    if connects {
        wifi::connect_wifi();
    }
    let has_wifi = wifi::is_wifi_up();
    let ip = ip();
    let network = has_wifi.then(live::network).flatten();
    let (battery, heat, has_power) = if wants.reads_power {
        (battery(has_mcu), battery_heat(has_mcu), true)
    } else {
        (prior.battery, prior.heat, false)
    };
    StatusSnapshot { has_wifi, ip, network, battery, heat, has_power }
}

type Pending = Arc<Mutex<Option<Power>>>;

type Notes = Arc<Mutex<Vec<Note>>>;

impl Plat {
    /// Opens the services; failures become `problems`.
    pub fn new() -> Plat {
        // The first count, before a thread can hold the allocator.
        linear::free_bytes();
        let mut problems = Vec::new();
        let mut new_3ds = false;
        // SAFETY: the pointer is to a live local.
        noted(&mut problems, Label::ServiceConsoleModel, check(unsafe { APT_CheckNew3DS(&raw mut new_3ds) }));
        let cfgu = noted(&mut problems, Label::ServiceConsoleSettings, Cfgu::new().map_err(from_ctru));
        let model = cfgu.is_some().then(|| config_byte(CFGU_GetSystemModel)).flatten();
        let region = cfgu.is_some().then(|| config_byte(CFGU_SecureInfoGetRegion)).flatten();
        let has_am = open_service(&mut problems, Label::ServiceTitleManager, amInit);
        let mut ready = false;
        // SAFETY: the pointer is to a live local.
        if has_am && (unsafe { AM_QueryAvailableExternalTitleDatabase(&raw mut ready) } < 0 || !ready) {
            // SAFETY: takes a plain flag.
            noted(
                &mut problems,
                Label::ServiceTitleDatabase,
                check(unsafe { AM_InitializeExternalTitleDatabase(false) }),
            );
        }
        open_service(&mut problems, Label::ServiceBatteryStatus, ptmuInit);
        // Kept open: no thread then meets a closing handle.
        open_service(&mut problems, Label::ServicePowerAndClock, ptmSysmInit);
        open_service(&mut problems, Label::ServiceWifiStatus, acInit);
        open_service(&mut problems, Label::ServiceWifiLock, ndmuInit);
        let mcu = open_service(&mut problems, Label::ServiceBatteryLevel, mcuHwcInit);
        let ps = noted(&mut problems, Label::ServiceRandomNumbers, Ps::new().map_err(from_ctru));
        let mut id: u64 = 0;
        // SAFETY: reads the launch environment; takes nothing.
        let is_homebrew = unsafe { envIsHomebrew() };
        // SAFETY: a plain query; `id` is a live local.
        let installed = !is_homebrew && unsafe { APT_GetProgramID(&raw mut id) } >= 0;
        let own = installed.then_some((id, Media::Sd));
        let names = am::Names::new();
        let mut plat = Plat {
            is_new_3ds: new_3ds,
            core: AtomicI32::new(if new_3ds { NEW_3DS_CORE } else { MAIN_CORE }),
            placed: AtomicBool::new(false),
            model: model.and_then(|index| MODELS.get(usize::from(index))).copied().unwrap_or(MODELS[0]),
            region,
            battery_mah: capacity_mah(model),
            firmware: firmware(),
            has_mcu: mcu,
            ps,
            _cfgu: cfgu,
            own,
            titles: Arc::new(Listing::new(names.kept_language())),
            names: Arc::new(names),
            poller: Arc::default(),
            power: Arc::default(),
            problems,
            feed: Mutex::new(None),
            notes: Arc::default(),
            pacing: sockets::Pacing::new(&MEASURED_IO),
            buffers: sockets::Buffers::default(),
            budget: Arc::new(Budget::for_heap(live::heap_bytes())),
            relisten: AtomicBool::new(false),
            is_verbose: AtomicBool::new(false),
            stage: Arc::default(),
            is_random_failing: AtomicBool::new(false),
            card: Arc::default(),
            default_formats: default_formats(region),
            status: Arc::default(),
            standing: Arc::default(),
        };
        plat.poller.rest(MEASURED_IO.poll_rest_us);
        plat.notes.locked().push(font::lend());
        let started = plat.start();
        noted(&mut plat.problems, Label::ServiceSocketPoller, started);
        plat
    }

    /// True once after the socket buffer size was changed.
    pub fn take_relisten(&self) -> bool {
        self.relisten.swap(false, Ordering::Relaxed)
    }

    /// Messages for the log since the last call.
    pub fn take_notes(&self) -> Vec<Note> {
        let mut notes = std::mem::take(&mut *self.notes.locked());
        notes.extend(led::take_failure().map(|cause| Note::led_failed(&cause)));
        notes
    }

    /// A launch, reboot or power off the API asked for.
    pub fn take_power(&self) -> Option<Power> {
        self.power.locked().take()
    }

    fn priority_on(role: Role, core: c_int) -> c_int {
        let is_main = core == MAIN_CORE;
        match (role, is_main) {
            (Role::Sound, false) => NEW_3DS_SOUND_PRIORITY,
            (Role::Sound, true) => SOUND_PRIORITY,
            (Role::Standing, _) => STANDING_PRIORITY,
            (Role::Listen | Role::Net, true) => MAIN_CORE_PRIORITY,
            (Role::Io | Role::Service, true) => MAIN_CORE_JOB_PRIORITY,
            (Role::Service, false) => NEW_3DS_SERVICE_PRIORITY,
            (_, false) => NEW_3DS_CORE_PRIORITY,
        }
    }

    /// Starts the socket poller.
    fn start(&self) -> io::Result<()> {
        let poller = self.poller.clone();
        self.spawn(Worker::Poll, Box::new(move || poller.run()))
    }

    /// Cached network, battery and heat snapshot.
    pub fn cached_status(&self) -> StatusSnapshot {
        self.status.snapshot()
    }

    /// Returns a newer status snapshot once a background sample finishes.
    pub fn take_status(&self, seen: u32) -> Option<(u32, StatusSnapshot)> {
        self.status.take_if_newer(seen)
    }

    /// True while the status is being read.
    pub fn is_status_busy(&self) -> bool {
        self.standing.is_running(Task::Status)
    }

    /// Each pass: keeps the standing thread at work.
    pub fn pass(&self, now: Instant, wants: Wants) {
        self.status.want(wants);
        self.standing.pass(self, now, || self.errands());
    }

    /// Reads the status at once, as `wants` says.
    pub fn poll_status(&self, wants: Wants) {
        self.status.want(wants);
        self.standing.order(Task::Status);
    }

    /// Joins Wi-Fi at the next status reading.
    pub fn connect_soon(&self) {
        self.status.want_connect();
    }

    /// Reads the lid at once, without waiting for it.
    pub fn poll_lid(&self) {
        self.standing.order(Task::Lid);
    }

    /// The standing thread sends light and speed, and ends.
    pub fn dismiss(&self) {
        self.standing.close();
    }

    /// Whether the standing thread still ends, unless it hangs.
    pub fn is_dismissing(&self, now: Instant) -> bool {
        self.standing.is_ending(now)
    }

    /// What the standing thread runs for each task.
    fn errands(&self) -> impl Fn(Task) + Send + 'static {
        let (has_mcu, status, card) = (self.has_mcu, self.status.clone(), self.card.clone());
        move |task| match task {
            Task::Light => power::send_light(),
            Task::Speed => power::send_speed(),
            Task::Lid => status.sample_lid(Instant::now(), is_lid_open),
            Task::Pad => diag::read_pad(has_mcu),
            Task::Status => {
                status.sample(|wants, connects, prior| read_status(wants, connects, prior, has_mcu));
                crate::nav::mark_finished();
            }
            Task::Card => card.look(card::slot),
        }
    }

    /// Cached lid state from the background probe.
    pub fn is_lid_open(&self) -> bool {
        self.status.is_lid_open()
    }

    /// The lid as read since `at`; else it is ordered.
    pub fn lid_since(&self, at: Instant) -> Option<bool> {
        let read = self.status.lid_since(at);
        if read.is_none() {
            self.poll_lid();
        }
        read
    }
}
