//! A console in memory, and a bench driving the screens.

mod bench;
mod console;
pub mod guard;
mod lens;
mod loader;
mod nonblocking;
mod read_only;
mod slow_fs;
mod sound;
mod spy;
mod titles;
mod updates;

use std::collections::VecDeque;
use std::io::{self, Read};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;
use std::time::Instant;

use server::clock::{Change, Reading};
use server::failure::Failure;
use server::firm::Luma;
use server::homebrew::fetch::{FetchError, Trust};
use server::host::HostSystem;
use server::loader::Message;
use server::lock::LockExt;
use server::music::player::Output;
use server::platform::{CoreLoad, ExefsPart, Fs, Media, PlayEvent, Random, Space};
use server::state::{Note, State};
use server::storage::joined::Storages;
use server::storage::{GameCardSlot, Storage};
use server::time::Formats;
use server::titles::contents::Content;
use server::titles::listing::Listing;
use ui::model::{Facts, Icon, Pair};

pub use self::bench::{Bench, answered, card, own_floor};
pub use self::guard::{GuardedFs, MainThreadGuard};
pub use self::lens::Lens;
pub use self::loader::Loader;
pub use self::read_only::ReadOnly;
pub use self::slow_fs::{Gate, SlowFs};
pub use self::sound::{WAIT, firmware, settled, wav};
pub use self::spy::SpyFs;
pub use self::updates::{NEWER, OWN, launched, package, restarted, site, stand_in};
use crate::platform::{
    Battery, Body, Camera, Download, Failed, Fixed, Inserted, Known, Memory, Pattern, Platform, Readings, Section,
    Slow, UpdateStage,
};

pub mod glass;

/// Bodies a site serves, by address.
pub type Served = Vec<(String, Vec<u8>)>;

/// No card; jobs run at once, the install queue apart.
pub struct Fake {
    listing: Listing,
    card: GameCardSlot,
    /// Every thread is taken: jobs do not start.
    pub is_full: AtomicBool,
    /// The console has no random bytes to give.
    pub is_secret_gone: AtomicBool,
    /// Flips the secret's first byte, so draws differ.
    pub secret_twist: AtomicU8,
    /// Screens' lanes run on threads of their own.
    pub lanes_apart: AtomicBool,
    /// Non-lane workers also run on threads of their own.
    pub workers_apart: AtomicBool,
    /// Every spawned worker runs on its own thread.
    pub all_workers_apart: AtomicBool,
    /// Panics when armed main-thread code calls blocking methods.
    pub guard: MainThreadGuard,
    /// Every `stay_connected` call recorded in order.
    pub stay_connected_calls: Mutex<Vec<bool>>,
    /// Cached IP returned without calling `Console::info`.
    pub cached_ip: Mutex<Option<Ipv4Addr>>,
    /// Apart lanes wait while a test holds this lock.
    pub lane_pause: Arc<Mutex<()>>,
    /// The scan reader thread fails with no thread free.
    pub scan_full: AtomicBool,
    /// Number of scan reader threads spawned.
    pub scan_spawns: AtomicUsize,
    /// Number of lane threads spawned.
    pub lane_spawns: AtomicUsize,
    /// Diagnostics calls recorded as `(section, thread)`; none is `fixed`.
    pub diag_reads: Mutex<Vec<(Option<Section>, ThreadId)>>,
    /// Ticket deletes wait while a test holds it.
    pub pause: Mutex<()>,
    /// The titles, the running one and installs.
    pub host: HostSystem,
    /// What downloads find; none is no network.
    site: Option<Served>,
    /// Addresses downloads asked for, in order.
    pub asked: Mutex<Vec<String>>,
    /// The trust each download asked for, in order.
    pub trusted: Mutex<Vec<Trust>>,
    pub is_new_3ds: bool,
    /// Every change of the motion sensors' state, in order.
    pub motion_changes: Mutex<Vec<bool>>,
    /// The update's stage, as the console reports it.
    pub update_stage: AtomicU8,
    pub loader: Mutex<Loader>,
    pub runs_as_homebrew: AtomicBool,
    /// Every title's ExeFS files.
    pub exefs: Mutex<Vec<(ExefsPart, Vec<u8>)>>,
    /// Every title a delete was asked for, in order.
    pub deleted: Mutex<Vec<u64>>,
    /// Every pattern the LED was told, failed calls included.
    pub led: Mutex<Vec<Pattern>>,
    /// The LED call fails.
    pub is_led_broken: AtomicBool,
    /// The cores and the network's name the console reports.
    pub cores: Mutex<Vec<CoreLoad>>,
    pub network: Mutex<Option<String>>,
    /// Times the console was read for the System tab.
    pub readings_taken: AtomicUsize,
    /// The memory the console reports.
    pub memory: Mutex<Memory>,
    /// The battery's level in percent.
    pub battery: AtomicU8,
    /// The outer camera.
    pub lens: Arc<Lens>,
    /// Titles' NCCH headers from their magic; others fail.
    pub ncch_heads: Mutex<Vec<(u64, Vec<u8>)>>,
    /// The play history; none is unreadable.
    pub plays: Mutex<Option<Vec<PlayEvent>>>,
    /// Scripted 32-bit secret draws, used first when non-empty.
    pub secret_offers: Mutex<VecDeque<u32>>,
    /// Scripted NAND space reading and optional hold gate.
    pub nand_space: Mutex<Option<Space>>,
    pub nand_gate: Gate,
    /// Optional storage returned by `open_storage` in tests.
    pub nand_fs: Mutex<Option<Arc<dyn Fs>>>,
    /// Clock reading returned by `read_clocks`; none fails.
    pub clocks: Mutex<Option<Reading>>,
    /// Threads that called `read_clocks`, in order.
    pub clock_reads: Mutex<Vec<ThreadId>>,
    /// Simulated lid, headphones and sound service tracking.
    pub sound: sound::State,
}

impl Fake {
    pub fn new() -> Fake {
        let (listing, card, host) = (Listing::new(0), GameCardSlot::default(), HostSystem::default());
        let (motion_changes, update_stage) = (Mutex::default(), AtomicU8::new(UpdateStage::Idle as u8));
        let (loader, runs_as_homebrew, exefs) = (Mutex::default(), AtomicBool::new(false), Mutex::default());
        Fake {
            listing,
            card,
            host,
            site: None,
            asked: Mutex::default(),
            trusted: Mutex::default(),
            is_full: AtomicBool::new(false),
            is_secret_gone: AtomicBool::new(false),
            secret_twist: AtomicU8::new(0),
            lanes_apart: AtomicBool::new(false),
            workers_apart: AtomicBool::new(false),
            all_workers_apart: AtomicBool::new(false),
            guard: MainThreadGuard::new(),
            stay_connected_calls: Mutex::default(),
            cached_ip: Mutex::default(),
            lane_pause: Arc::default(),
            scan_full: AtomicBool::new(false),
            scan_spawns: AtomicUsize::new(0),
            lane_spawns: AtomicUsize::new(0),
            diag_reads: Mutex::default(),
            pause: Mutex::default(),
            is_new_3ds: true,
            motion_changes,
            update_stage,
            loader,
            runs_as_homebrew,
            exefs,
            deleted: Mutex::default(),
            led: Mutex::default(),
            is_led_broken: AtomicBool::new(false),
            cores: Mutex::default(),
            network: Mutex::default(),
            readings_taken: AtomicUsize::new(0),
            memory: Mutex::default(),
            battery: AtomicU8::new(100),
            lens: Arc::default(),
            ncch_heads: Mutex::default(),
            plays: Mutex::default(),
            secret_offers: Mutex::default(),
            nand_space: Mutex::default(),
            nand_gate: Gate::open(),
            nand_fs: Mutex::default(),
            clocks: Mutex::default(),
            clock_reads: Mutex::default(),
            sound: sound::State::default(),
        }
    }

    /// Running as installed title `own`, online to `site`.
    pub fn installed(own: u64, site: Served) -> Fake {
        let mut fake = Fake { site: Some(site), ..Fake::new() };
        (fake.host.own, fake.host.replaces) = (Some((own, Media::Sd)), true);
        fake
    }

    /// Whether the motion sensors are on now.
    pub fn is_motion_on(&self) -> bool {
        self.motion_changes.locked().last().copied().unwrap_or(false)
    }
}

/// Downloads from the fake's site, or no network.
struct Site<'a>(&'a Fake, Trust);

impl Download for Site<'_> {
    fn get(&mut self, url: &str, sink: &mut dyn FnMut(&mut dyn Read) -> Body) -> Result<Body, FetchError> {
        self.0.asked.locked().push(url.to_string());
        self.0.trusted.locked().push(self.1);
        let site = self.0.site.as_ref().ok_or(FetchError::NoNetwork)?;
        let (_, body) = site.iter().find(|(at, _)| at == url).ok_or_else(|| {
            FetchError::Status(404, server::homebrew::response::Target::parse(url).map(|target| target.host))
        })?;
        Ok(sink(&mut body.as_slice()))
    }
}

impl Platform for Fake {
    fn open_sound(&self) -> io::Result<Box<dyn Output>> {
        Ok(self.sound.open())
    }

    fn is_lid_closed(&self) -> bool {
        self.sound.is_lid_closed.load(Ordering::Relaxed)
    }

    fn refresh_lid_now(&self) -> Option<bool> {
        Some(self.sound.refresh_lid_now())
    }

    fn has_headphones(&self) -> bool {
        self.sound.has_headphones.load(Ordering::Relaxed)
    }

    fn set_led(&self, pattern: &Pattern) -> io::Result<()> {
        self.led.locked().push(*pattern);
        if self.is_led_broken.load(Ordering::Relaxed) { Err(io::ErrorKind::Unsupported.into()) } else { Ok(()) }
    }

    fn is_new_3ds(&self) -> bool {
        self.is_new_3ds
    }

    fn model(&self) -> &'static str {
        "New 3DS"
    }

    fn firmware(&self) -> &'static str {
        "11.17.0-50"
    }

    fn problems(&self) -> &[Note] {
        &[]
    }

    fn set_verbose(&self, _is_on: bool) {}

    fn secret(&self, buffer: &mut [u8]) -> io::Result<()> {
        if self.is_secret_gone.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        if let Some(offer) = self.secret_offers.locked().pop_front() {
            buffer.fill(0);
            let bytes = offer.to_be_bytes();
            let take = buffer.len().min(bytes.len());
            buffer[..take].copy_from_slice(&bytes[..take]);
            return Ok(());
        }
        self.random(buffer);
        if let Some(first) = buffer.first_mut() {
            *first ^= self.secret_twist.load(Ordering::Relaxed);
        }
        Ok(())
    }

    fn has_random(&self) -> bool {
        true
    }

    fn clear_relisten(&self) {}

    fn battery(&self) -> Battery {
        self.guard.check("Platform::battery");
        Battery { level: Some(self.battery.load(Ordering::Relaxed)), is_charging: false }
    }

    fn battery_mah(&self) -> u32 {
        1300
    }

    fn readings(&self) -> Readings {
        self.readings_taken.fetch_add(1, Ordering::Relaxed);
        Readings {
            cores: self.cores.locked().clone(),
            mhz: if self.is_new_3ds { 804 } else { 268 },
            memory: *self.memory.locked(),
            wifi: 0,
            network: self.network.locked().clone(),
            battery: None,
            is_charging: false,
            heat: None,
        }
    }

    fn ip(&self) -> String {
        String::new()
    }

    fn stay_connected(&self, is_on: bool) {
        self.guard.check("Platform::stay_connected");
        self.stay_connected_calls.locked().push(is_on);
    }

    fn nand_space(&self) -> Option<Space> {
        self.guard.check("Platform::nand_space");
        self.nand_gate.pass();
        *self.nand_space.locked()
    }

    fn default_formats(&self) -> Formats {
        Formats::default()
    }

    fn luma(&self) -> Option<Luma> {
        self.loader.locked().luma.clone()
    }

    fn update_stage(&self) -> UpdateStage {
        UpdateStage::ALL[usize::from(self.update_stage.load(Ordering::Relaxed))]
    }

    fn set_motion(&self, is_on: bool) {
        let mut changes = self.motion_changes.locked();
        if changes.last().copied().unwrap_or(false) != is_on {
            changes.push(is_on);
        }
    }

    fn listing(&self) -> &Listing {
        &self.listing
    }

    fn recheck_games(&self) {}

    fn load_titles(self: Arc<Self>, _state: &Arc<State>, _storages: &Arc<Storages>) {}

    fn icon_language(&self) -> usize {
        1
    }

    fn game_card(&self) -> Option<Arc<Inserted>> {
        None
    }

    fn card_stamp(&self) -> u32 {
        0
    }

    fn game_card_files(&self) -> GameCardSlot {
        self.card.clone()
    }

    fn open_storage(&self, _storage: Storage) -> io::Result<Arc<dyn Fs>> {
        self.guard.check("Platform::open_storage");
        self.nand_fs.locked().clone().ok_or_else(|| io::ErrorKind::Unsupported.into())
    }

    fn large_icon(&self, _id: u64, _media: Media) -> Option<Icon> {
        self.guard.check("Platform::large_icon");
        None
    }

    fn icon_file(&self, _id: u64, _media: Media) -> io::Result<Vec<u8>> {
        self.guard.check("Platform::icon_file");
        Err(io::ErrorKind::NotFound.into())
    }

    fn banner_file(&self, _id: u64, _media: Media) -> io::Result<Vec<u8>> {
        self.guard.check("Platform::banner_file");
        Err(io::ErrorKind::NotFound.into())
    }

    fn ncch_head(&self, id: u64, _media: Media) -> io::Result<Vec<u8>> {
        self.guard.check("Platform::ncch_head");
        let heads = self.ncch_heads.locked();
        let head = heads.iter().find(|(title, _)| *title == id).map(|(_, head)| head.clone());
        head.ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn contents(&self, _id: u64, _media: Media) -> Option<Vec<Content>> {
        self.guard.check("Platform::contents");
        None
    }

    fn extdata_id(&self, _id: u64, _media: Media) -> Option<u64> {
        self.guard.check("Platform::extdata_id");
        None
    }

    fn pending_titles(&self) -> io::Result<u32> {
        self.guard.check("Platform::pending_titles");
        Ok(0)
    }

    fn clear_pending_titles(&self) -> io::Result<()> {
        self.guard.check("Platform::clear_pending_titles");
        Ok(())
    }

    fn remove_stale_tickets(&self, _title: u64) -> io::Result<usize> {
        self.guard.check("Platform::remove_stale_tickets");
        Ok(0)
    }

    fn cert_chain(&self) -> io::Result<Vec<u8>> {
        self.guard.check("Platform::cert_chain");
        Err(Failure::CertificatesMissing.io(io::ErrorKind::NotFound))
    }

    fn read_clocks(&self) -> io::Result<Reading> {
        self.guard.check("Platform::read_clocks");
        self.clock_reads.locked().push(std::thread::current().id());
        self.clocks.locked().ok_or_else(|| io::ErrorKind::Unsupported.into())
    }

    fn system_time(&self) -> i64 {
        0
    }

    fn change_clocks(&self, _changes: &[Change], _planned: Instant) -> Result<(), Failed> {
        self.guard.check("Platform::change_clocks");
        Ok(())
    }

    fn fixed(&self) -> Fixed {
        self.guard.check("Platform::fixed");
        self.diag_reads.locked().push((None, std::thread::current().id()));
        spy::unread_fixed()
    }

    fn unread_fixed(&self) -> Fixed {
        spy::unread_fixed()
    }

    fn read_slow(&self) -> Slow {
        self.guard.check("Platform::read_slow");
        spy::unread_slow()
    }

    fn unread_slow(&self) -> Slow {
        spy::unread_slow()
    }

    /// One row: the use rate, tagged when showing IDs.
    fn facts(&self, _fixed: &Fixed, _slow: &Slow, section: Section, shows_ids: bool, known: &Known) -> Facts {
        self.diag_reads.locked().push((Some(section), std::thread::current().id()));
        Facts {
            title: crate::language::string(section.label()),
            rows: vec![Pair::new(if shows_ids { "ids" } else { "" }, known.use_rate)],
            table: None,
        }
    }

    fn downloads(&self, trust: Trust) -> Box<dyn Download + '_> {
        Box::new(Site(self, trust))
    }

    fn tell_homebrew_loader(&self, messages: &[Message]) -> io::Result<()> {
        self.guard.check("Platform::tell_homebrew_loader");
        self.loader.locked().tell(messages)
    }

    fn runs_as_homebrew(&self) -> bool {
        self.runs_as_homebrew.load(Ordering::Relaxed)
    }

    fn open_camera(&self) -> io::Result<Box<dyn Camera>> {
        self.guard.check("Platform::open_camera");
        self.lens.open()
    }
}

#[test]
fn core_app_types_stay_within_size_budgets() {
    const { assert!(size_of::<crate::app::App>() <= 2048) };
    const { assert!(size_of::<crate::nav::Nav>() <= 2560) };
    const { assert!(size_of::<crate::screen::Screens>() <= 2048) };
}
