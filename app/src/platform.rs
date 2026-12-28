//! What the screens ask of the console beyond `System`.

mod arrivals;
mod away;
mod backlight;
mod camera;
mod card;
mod diag;
mod home;
mod led;
mod lifecycle;
mod memory;
mod relay;
mod standing;
mod status;

use std::io::{self, Read};
use std::sync::Arc;
use std::time::Instant;

use server::clock::{Change, Reading};
use server::firm::Luma;
use server::homebrew::check::Failure;
use server::homebrew::fetch::{FetchError, Trust};
use server::loader::Message;
use server::music::player::Output;
use server::platform::{CoreLoad, Fs, Media, Space, System, Title};
use server::state::{Note, State};
use server::storage::joined::Storages;
use server::storage::{GameCardSlot, Storage};
use server::time::Formats;
use server::titles::contents::Content;
use server::titles::listing::Listing;
use ui::model::{Facts, Icon};

pub use self::arrivals::Arrivals;
pub use self::away::{Away, Behind};
pub use self::backlight::Backlight;
pub use self::camera::{Camera, Ended, HEIGHT, PIXELS, Picture, Recoveries, WIDTH, luminance};
pub use self::card::{CardRead, CardWatcher, Inserted, Meta, Slot};
pub use self::diag::{Fact, Fixed, Gyro, Known, MotionReading, PadReading, Panels, Raw, Section, Slow};
pub use self::home::{HomeDoor, HomeHold};
pub use self::led::{Glow, Led, PATTERN_BYTES, Pattern};
pub use self::lifecycle::{Ending, Lifecycle};
pub use self::memory::{Areas, Memory, application_area, installed_ram};
pub use self::relay::{Answer, Relay};
pub use self::standing::{Standing, Task};
pub use self::status::{StatusSampler, StatusSnapshot, Wants};

/// How far an update of the running app has come.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum UpdateStage {
    Idle,
    Updating,
    /// Installed; the app restarts.
    Updated,
}

impl UpdateStage {
    pub const ALL: [UpdateStage; 3] = [UpdateStage::Idle, UpdateStage::Updating, UpdateStage::Updated];
}

/// The battery as the MCU or ptm:u reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Battery {
    /// Percent, when readable.
    pub level: Option<u8>,
    pub is_charging: bool,
}

/// Live readings: load, memory, Wi-Fi, power.
pub struct Readings {
    pub cores: Vec<CoreLoad>,
    /// The processor's clock in MHz.
    pub mhz: u32,
    /// Pools and areas of memory.
    pub memory: Memory,
    /// Bars, 0 to 3.
    pub wifi: u8,
    /// The Wi-Fi network's name, when told.
    pub network: Option<String>,
    /// Percent.
    pub battery: Option<u8>,
    pub is_charging: bool,
    /// Degrees Celsius.
    pub heat: Option<i8>,
}

/// The clock call that failed, and how.
pub struct Failed {
    pub call: &'static str,
    pub error: io::Error,
}

/// A downloaded body as a check reads it.
pub type Body = Result<Vec<u8>, Failure>;

/// Downloads for one job; each host is looked up once.
pub trait Download {
    /// GETs `url`, its body into `sink`, until `stop` says so.
    fn get(
        &mut self,
        url: &str,
        stop: &dyn Fn() -> bool,
        sink: &mut dyn FnMut(&mut dyn Read) -> Body,
    ) -> Result<Body, FetchError>;
}

/// The console as the screens and their jobs see it.
pub trait Platform: System {
    fn is_new_3ds(&self) -> bool;
    fn model(&self) -> &str;
    fn firmware(&self) -> &str;
    /// Services that failed to start, for the log.
    fn problems(&self) -> &[Note];
    /// Follows whether verbose lines are wanted.
    fn set_verbose(&self, is_on: bool);
    /// Whether secrets can be made this run.
    fn has_random(&self) -> bool;
    /// True once after the socket buffer size was changed.
    fn take_relisten(&self) -> bool;
    fn battery(&self) -> Battery;
    /// The nominal capacity of this console's battery, in mAh.
    fn battery_mah(&self) -> u32;
    fn readings(&self) -> Readings;
    fn ip(&self) -> String;
    /// Room on the console's NAND.
    fn nand_space(&self) -> Option<Space>;
    /// Date and time patterns for the console's region.
    fn default_formats(&self) -> Formats;
    /// Luma3DS's version and commit, when it runs.
    fn luma(&self) -> Option<Luma>;
    fn update_stage(&self) -> UpdateStage;
    /// Switches both motion sensors; a repeated state asks nothing.
    fn set_motion(&self, is_on: bool);
    /// The installed titles, read in stages.
    fn listing(&self) -> &Listing;
    /// Looks for forwarders' games again, as after file changes.
    fn recheck_games(&self);
    /// Reads the titles' rows of a new games table.
    fn reread_facts(&self);
    /// Lists and reads titles on another thread, one at once.
    fn load_titles(self: Arc<Self>, state: &Arc<State>, storages: &Arc<Storages>);
    /// The console's language, as icon files number them.
    fn icon_language(&self) -> usize;
    /// The card in the slot, once read.
    fn game_card(&self) -> Option<Arc<Inserted>>;
    /// Moves whenever the card shown may differ.
    fn card_stamp(&self) -> u32;
    /// Where the storages find the card's files.
    fn game_card_files(&self) -> GameCardSlot;
    fn open_storage(&self, storage: Storage) -> io::Result<Arc<dyn Fs>>;
    fn large_icon(&self, id: u64, media: Media) -> Option<Icon>;
    fn icon_file(&self, id: u64, media: Media) -> io::Result<Vec<u8>>;
    fn banner_file(&self, id: u64, media: Media) -> io::Result<Vec<u8>>;
    /// The main content's NCCH header, magic through flags.
    fn ncch_head(&self, id: u64, media: Media) -> io::Result<Vec<u8>>;
    /// Each installed content's index and size.
    fn contents(&self, id: u64, media: Media) -> Option<Vec<Content>>;
    fn extdata_id(&self, id: u64, media: Media) -> Option<u64>;
    /// Titles the title manager holds half installed.
    fn pending_titles(&self) -> io::Result<u32>;
    fn clear_pending_titles(&self) -> io::Result<()>;
    /// Removes the app's tickets earlier builds left.
    fn remove_stale_tickets(&self, title: u64) -> io::Result<usize>;
    /// The chain from this console's own certificate store.
    fn cert_chain(&self) -> io::Result<Vec<u8>>;
    /// Both clocks now.
    fn read_clocks(&self) -> io::Result<Reading>;
    /// The system time HOME shows.
    fn system_time(&self) -> i64;
    /// Makes `changes`, planned at `planned`, in their order.
    fn change_clocks(&self, changes: &[Change], planned: Instant) -> Result<(), Failed>;
    /// What stays the same while the app runs.
    fn fixed(&self) -> Fixed;
    /// Dashes, until the one-time readings arrive.
    fn unread_fixed(&self) -> Fixed;
    /// Readings that take long, for another thread.
    fn read_slow(&self) -> Slow;
    /// Dashes, until the slow readings arrive.
    fn unread_slow(&self) -> Slow;
    /// One page of facts; identifiers only when `shows_ids` is set.
    fn facts(&self, fixed: &Fixed, slow: &Slow, section: Section, shows_ids: bool, known: &Known) -> Facts;
    /// Downloads whose certificates are checked as `trust` asks.
    fn downloads(&self, trust: Trust) -> Box<dyn Download + '_>;
    /// Sends Luma3DS's homebrew loader `messages`; none only checks it answers.
    fn tell_homebrew_loader(&self, messages: &[Message]) -> io::Result<()>;
    /// Whether the app runs as a `.3dsx`.
    fn runs_as_homebrew(&self) -> bool;
    /// Notes `pattern` for the worker that lights the LED.
    fn want_led(&self, pattern: &Pattern);
    /// Starts the outer camera; it stops when dropped.
    fn open_camera(&self) -> io::Result<Box<dyn Camera>>;
    /// Opens the sound service for the sound thread.
    fn open_sound(&self) -> io::Result<Box<dyn Output>>;
    /// Whether the console's lid is currently closed.
    fn is_lid_closed(&self) -> bool {
        false
    }
    /// Whether headphones are currently plugged in.
    fn has_headphones(&self) -> bool {
        false
    }
    /// Console region byte from secure info, when known.
    fn region(&self) -> Option<u8> {
        None
    }
    /// Keeps background Wi-Fi services off while serving.
    fn stay_connected(&self, _is_on: bool) {}
    /// Whether a launch, reboot or power off waits to run.
    fn has_power(&self) -> bool {
        false
    }
}

impl dyn Platform + '_ {
    /// Whether the titles are listed, or being listed now.
    pub fn has_titles(&self) -> bool {
        self.listing().is_listed_now()
    }

    /// As `has_titles`, or those on the SD card alone.
    pub fn knows_titles(&self) -> bool {
        self.listing().is_known_now()
    }

    /// Whether a reader should start: unlisted, or titles wait.
    pub fn wants_titles_read(&self) -> bool {
        self.listing().wants_reader_now()
    }

    /// The title list when the lock is free, at once.
    pub fn titles_now(&self) -> Option<Vec<Title>> {
        self.listing().with_now(<[Title]>::to_vec)
    }

    /// Runs `read` on the title list, unless busy or unlisted.
    pub fn with_titles_now<T>(&self, read: impl FnOnce(&[Title]) -> T) -> Option<T> {
        self.listing().with_now(read)
    }

    /// As `with_titles_now`, system memory's missing if told so.
    pub fn with_known_titles_now<T>(&self, read: impl FnOnce(&[Title], bool) -> T) -> Option<T> {
        self.listing().with_known_now(read)
    }

    /// Runs `read` on the titles; empty while busy or unlisted.
    pub fn with_listed<T>(&self, read: impl FnOnce(&[Title]) -> T) -> T {
        self.listing().with_listed(read)
    }

    /// The games table's rows for the titles, as last read.
    pub fn title_facts(&self) -> Arc<server::games::Facts> {
        self.listing().facts()
    }

    /// Moves whenever a row of the list changes.
    pub fn titles_stamp(&self) -> u32 {
        self.listing().stamp()
    }

    /// Moves as titles come and go, or are relisted.
    pub fn titles_turn(&self) -> u32 {
        self.listing().turn()
    }
}
