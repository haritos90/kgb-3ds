//! The console in memory: titles, installs, power and sockets.

use std::fs::File;
use std::io::{self, Read};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::fd::RawFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::ffi::{self, POLL_IN, POLL_OUT};
use super::install::{HostInstall, remove_twl_title};
use super::{HostFs, Shelf, Sites};
use crate::failure::Failure;
use crate::homebrew::fetch::{FetchError, Trust};
use crate::lock::LockExt;
use crate::net::waits::{Deadline, Wake, Watch};
use crate::platform::{
    Answer, Console, Covers, Fs, InstallMode, InstallSink, Installs, Internet, Io, Live, Media, Pacing, Package,
    PlayEvent, Power, Random, RawTicket, Rest, SaveArchive, SaveFormat, Sockets, SysInfo, Threads, Ticket, TicketCopy,
    Tie, Title, Titles, UNPACED_IO, Worker,
};
use crate::pump::Budget;
use crate::storage::Storage;
use crate::title_id;

/// How often an idle wait reads its stop flag.
const STOP_CHECK: Duration = Duration::from_millis(50);
#[cfg(test)]
type SpawnHook = Box<dyn FnMut(Worker) + Send>;
/// Longer than any test waits.
#[cfg(test)]
const FOR_GOOD: Duration = Duration::from_hours(1);

pub struct HostSystem {
    titles: Arc<Mutex<Vec<Title>>>,
    pub info: SysInfo,
    /// What System reads live; none like a computer.
    pub live: Option<Live>,
    pub own: Option<(u64, Media)>,
    /// The `.3dsx` the app runs as.
    pub program: Option<String>,
    pub install_delay: Duration,
    pub power: Arc<Mutex<Vec<Power>>>,
    pub io: Mutex<Io>,
    /// Lets a package of the running title install over it.
    pub replaces: bool,
    /// The last package's bytes, as installed.
    pub installed: Arc<Mutex<Vec<u8>>>,
    /// Where packages take card room; none takes any.
    pub shelf: Arc<Mutex<Option<Shelf>>>,
    /// The threads started, in order.
    pub started: Arc<Mutex<Vec<Worker>>>,
    /// Zeros every HTTPS download gets; none fails it.
    pub web_bytes: Option<u64>,
    /// Fails every HTTPS fetch or handshake with this error.
    pub web_error: Option<FetchError>,
    /// What links answer.
    pub sites: Arc<Sites>,
    /// Refuses every new thread.
    pub has_no_threads: bool,
    /// The room uploads share; unbounded unless a test sizes it.
    pub budget: Arc<Budget>,
    /// Games' saves as folders named by ID; none keeps none.
    pub saves: Option<PathBuf>,
    /// TWL NAND root folder; none marks it unsupported.
    pub twl_nand: Option<PathBuf>,
    /// Modes passed to `begin_install`, in order.
    pub install_modes: Arc<Mutex<Vec<InstallMode>>>,
    /// When set, `format_save` fails.
    pub fail_format_save: AtomicBool,
    /// No installed version can be read.
    pub fail_version: AtomicBool,
    /// When set, a listener with buffer sizes fails.
    pub fail_sizes: AtomicBool,
    /// When set, `open_twl_nand` fails.
    pub fail_twl_nand: AtomicBool,
    /// When set, no title may install.
    pub is_behind_home: AtomicBool,
    /// When set, no secret can be made.
    pub fail_random: AtomicBool,
    /// When set, the app only ends: no request starts.
    pub is_ending: AtomicBool,
    /// The address the server listens on.
    pub listens_on: Ipv4Addr,
    /// The play history; none is unreadable.
    pub plays: Mutex<Option<Vec<PlayEvent>>>,
    /// Titles stay unread, as on a slow console.
    is_reading: bool,
    /// How often the title list was dropped.
    pub forgotten: AtomicU32,
    /// Whole signed tickets, in the order held.
    tickets: Arc<Mutex<Vec<Vec<u8>>>>,
    /// Runs right before a worker thread starts.
    #[cfg(test)]
    pub on_spawn: Mutex<Option<SpawnHook>>,
    /// Told of each idle wait, which then never times out.
    #[cfg(test)]
    pub on_idle: Mutex<Option<std::sync::mpsc::Sender<()>>>,
}
impl HostSystem {
    /// Leaves every title waiting to be read.
    pub fn slow(self) -> Self {
        Self { is_reading: true, ..self }
    }
}
impl Default for HostSystem {
    fn default() -> Self {
        Self {
            titles: Arc::new(Mutex::new(Vec::new())),
            info: SysInfo {
                model: "Host".into(),
                is_new_3ds: true,
                firmware: std::env::consts::OS.into(),
                ip: "127.0.0.1".into(),
                wifi: 3,
                ..SysInfo::default()
            },
            live: None,
            program: None,
            own: std::env::var("HOST_OWN_TITLE")
                .ok()
                .and_then(|text| u64::from_str_radix(text.trim_start_matches("0x"), 16).ok())
                .map(|id| (id, Media::Sd)),
            install_delay: Duration::from_millis(
                std::env::var("HOST_INSTALL_MS_PER_MB").ok().and_then(|text| text.parse().ok()).unwrap_or(0),
            ),
            power: Arc::default(),
            io: Mutex::new(UNPACED_IO),
            replaces: false,
            installed: Arc::default(),
            shelf: Arc::default(),
            started: Arc::default(),
            web_bytes: None,
            web_error: None,
            sites: Arc::default(),
            has_no_threads: false,
            budget: Arc::new(Budget::unbounded()),
            saves: None,
            twl_nand: None,
            install_modes: Arc::default(),
            fail_format_save: AtomicBool::new(false),
            fail_version: AtomicBool::new(false),
            fail_sizes: AtomicBool::new(false),
            fail_twl_nand: AtomicBool::new(false),
            is_behind_home: AtomicBool::new(false),
            fail_random: AtomicBool::new(false),
            is_ending: AtomicBool::new(false),
            listens_on: Ipv4Addr::UNSPECIFIED,
            plays: Mutex::default(),
            is_reading: false,
            forgotten: AtomicU32::new(0),
            tickets: Arc::default(),
            #[cfg(test)]
            on_spawn: Mutex::default(),
            #[cfg(test)]
            on_idle: Mutex::default(),
        }
    }
}
impl HostSystem {
    /// Lists `title` as installed.
    pub fn add_title(&self, title: Title) {
        self.titles.locked().push(title);
    }

    /// Holds `ticket`, whole and signed.
    pub fn add_ticket(&self, ticket: Vec<u8>) {
        self.tickets.locked().push(ticket);
    }

    /// The tickets held, read by `read`.
    fn held<T>(&self, read: impl FnMut((&Vec<u8>, RawTicket)) -> Option<T>) -> Vec<T> {
        let tickets = self.tickets.locked();
        tickets.iter().filter_map(|bytes| Some((bytes, RawTicket::parse(bytes)?))).filter_map(read).collect()
    }
}

/// Idle waits poll briefly, so a stop ends them.
fn idle_wait(fd: RawFd, until: Deadline, stop: &AtomicBool) -> io::Result<bool> {
    while !stop.load(Ordering::Acquire) {
        if until.is_past() {
            return Ok(false);
        }
        if ffi::wait(fd, POLL_IN, Deadline::after(until.left().min(STOP_CHECK)))? {
            return Ok(!stop.load(Ordering::Acquire));
        }
    }
    Ok(false)
}

impl Threads for HostSystem {
    fn spawn(&self, worker: Worker, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        if self.has_no_threads {
            return Err(Failure::NoThread.io(io::ErrorKind::Other));
        }
        self.started.locked().push(worker);
        #[cfg(test)]
        if let Some(hook) = self.on_spawn.locked().as_mut() {
            hook(worker);
        }
        #[expect(clippy::disallowed_methods, reason = "host stand-in implements Worker thread spawning")]
        std::thread::Builder::new().name(worker.as_str().into()).spawn(work).map(|_| ())
    }
}

impl Sockets for HostSystem {
    fn listen_address(&self) -> Ipv4Addr {
        self.listens_on
    }
    fn listen_sized(&self, port: u16, receive: u32, send: u32) -> io::Result<TcpListener> {
        let is_refused = self.fail_sizes.load(Ordering::Relaxed) && (receive, send) != (0, 0);
        if is_refused { Err(io::ErrorKind::InvalidInput.into()) } else { self.listen(port) }
    }
    fn tune(&self, stream: &TcpStream) {
        let _ = stream.set_nodelay(true);
    }
    fn readable(&self, fd: RawFd, until: Deadline, wake: Wake<'_>) -> io::Result<bool> {
        match wake {
            Wake::Prompt => ffi::wait(fd, POLL_IN, until),
            Wake::Idle(stop) => {
                #[cfg(test)]
                let has_watcher = self.on_idle.locked().as_ref().is_some_and(|told| told.send(()).is_ok());
                #[cfg(test)]
                let until = if has_watcher { Deadline::after(FOR_GOOD) } else { until };
                idle_wait(fd, until, stop)
            }
        }
    }
    fn writable(&self, fd: RawFd, until: Deadline) -> io::Result<bool> {
        ffi::wait(fd, POLL_OUT, until)
    }
}

impl Pacing for HostSystem {
    fn io(&self) -> Io {
        *self.io.locked()
    }
    fn set_io(&self, io: Io) -> bool {
        *self.io.locked() = io;
        true
    }
    fn upload_budget(&self) -> Arc<Budget> {
        self.budget.clone()
    }
}

impl Internet for HostSystem {
    fn fetch(&self, _url: &str, _: Trust, read: &mut dyn FnMut(&mut dyn Read) -> io::Result<u64>) -> io::Result<u64> {
        if let Some(error) = &self.web_error {
            return Err(io::Error::other(error.clone()));
        }
        let bytes = self.web_bytes.ok_or(io::ErrorKind::Unsupported)?;
        read(&mut io::repeat(0).take(bytes))
    }

    fn handshake(&self, _url: &str, trust: Trust) -> io::Result<Duration> {
        if let Some(error) = &self.web_error
            && (trust != Trust::Unchecked || !matches!(error, FetchError::Certificate(_)))
        {
            return Err(io::Error::other(error.clone()));
        }
        self.web_bytes.ok_or(io::ErrorKind::Unsupported)?;
        Ok(Duration::ZERO)
    }

    fn link(
        &self,
        url: &str,
        trust: Trust,
        rest: Option<&Rest>,
        watch: &Watch<'_>,
        take: &mut dyn FnMut(Answer<'_>) -> io::Result<u64>,
    ) -> io::Result<u64> {
        if let Some(error) = self.web_error.as_ref().filter(|_| trust != Trust::Unchecked) {
            return Err(io::Error::other(error.clone()));
        }
        self.sites.get(url, rest, watch, take)
    }
}

impl Console for HostSystem {
    fn info(&self) -> SysInfo {
        self.info.clone()
    }
    fn power(&self, action: Power) -> io::Result<()> {
        self.power.locked().push(action);
        Ok(())
    }
    fn live(&self) -> Option<Live> {
        self.live.clone()
    }
    fn is_ending(&self) -> bool {
        self.is_ending.load(Ordering::Acquire)
    }
}

impl Random for HostSystem {
    fn secret(&self, buffer: &mut [u8]) -> io::Result<()> {
        if self.fail_random.load(Ordering::Acquire) {
            return Err(Failure::RandomUnavailable.io(io::ErrorKind::Unsupported));
        }
        File::open("/dev/urandom")?.read_exact(buffer)
    }
}

impl Titles for HostSystem {
    fn own_title(&self) -> Option<(u64, Media)> {
        self.own
    }
    fn own_program(&self) -> Option<String> {
        self.program.clone()
    }
    fn titles(&self, reads_names: bool) -> io::Result<Vec<Title>> {
        let mut titles = self.titles.locked().clone();
        if reads_names {
            for title in &mut titles {
                title.name = format!("Title {:016X}", title.id);
            }
        }
        Ok(titles)
    }
    fn with_titles(&self, read: &mut dyn FnMut(&[Title])) -> io::Result<()> {
        if self.fail_version.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Other.into());
        }
        read(&self.titles(true)?);
        Ok(())
    }
    fn listed(&self, read: &mut dyn FnMut(&[Title])) -> bool {
        read(&self.titles.locked());
        true
    }
    fn forget_titles(&self) {
        self.forgotten.fetch_add(1, Ordering::Relaxed);
    }
    fn is_reading_title(&self, _id: u64, _media: Media) -> bool {
        self.is_reading
    }
    fn delete_title(&self, id: u64, media: Media) -> io::Result<()> {
        let mut titles = self.titles.locked();
        let before = titles.len();
        titles.retain(|title| title.id != id || title.media != Some(media));
        if before == titles.len() { Err(Failure::UnknownTitle.io(io::ErrorKind::NotFound)) } else { Ok(()) }
    }
    fn open_save(&self, title: u64, media: Media) -> io::Result<Box<dyn SaveArchive>> {
        let folder = self.saves.as_ref().map(|root| root.join(title_id::hex(title).to_string()));
        match folder.filter(|folder| media == Media::Sd && folder.is_dir()) {
            Some(folder) => Ok(Box::new(HostFs::new(folder)?)),
            None => Err(Failure::NotFound.io(io::ErrorKind::NotFound)),
        }
    }
    fn save_format(&self, title: u64, media: Media) -> io::Result<SaveFormat> {
        let folder = self.saves.as_ref().map(|root| root.join(title_id::hex(title).to_string()));
        if folder.is_some_and(|folder| media == Media::Sd && folder.is_dir()) {
            Ok(SaveFormat { directories: 16, files: 16, is_duplicate: true })
        } else {
            Err(Failure::NotFound.io(io::ErrorKind::NotFound))
        }
    }
    fn format_save(&self, title: u64, media: Media, _format: SaveFormat) -> io::Result<()> {
        if self.fail_format_save.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Other.into());
        }
        if media == Media::Sd
            && let Some(root) = &self.saves
        {
            let folder = root.join(title_id::hex(title).to_string());
            if folder.exists() {
                std::fs::remove_dir_all(&folder)?;
            }
            std::fs::create_dir_all(&folder)?;
        }
        Ok(())
    }
    fn open_twl_nand(&self) -> io::Result<Arc<dyn Fs>> {
        if self.fail_twl_nand.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Other.into());
        }
        match &self.twl_nand {
            Some(root) => Ok(Arc::new(HostFs::new(root)?.on(Storage::TwlNand))),
            None => Err(io::ErrorKind::Unsupported.into()),
        }
    }
    fn delete_secure_value(&self, _title: u64) -> io::Result<bool> {
        Ok(false)
    }
    fn tickets(&self, titles: &[u64]) -> Vec<Ticket> {
        self.held(|(bytes, raw)| {
            let (title, id, version, size) = (raw.title, raw.id, raw.version, bytes.len() as u32);
            let console = Tie::of(Some(raw.console), None);
            let ticket = Ticket {
                title,
                id,
                version,
                size,
                launch_limit: None,
                covers: Covers::All,
                raw: Some(raw),
                console,
                is_stored: true,
            };
            titles.contains(&title).then_some(ticket)
        })
    }
    fn ticket_titles(&self) -> io::Result<Vec<u64>> {
        Ok(self.held(|(_, raw)| Some(raw.title)))
    }
    fn ticket_ids(&self, title: u64) -> io::Result<Vec<u64>> {
        Ok(self.held(|(_, raw)| (raw.title == title).then_some(raw.id)))
    }
    fn ticket_copy(&self, title: u64, id: u64) -> io::Result<TicketCopy> {
        let found = self.held(|(bytes, raw)| (raw.title == title && raw.id == id).then(|| bytes.clone()));
        let bytes = found.into_iter().next().ok_or_else(|| Failure::NotFound.io(io::ErrorKind::NotFound))?;
        Ok(TicketCopy { listed: Some(bytes.len() as u64), bytes })
    }
    fn delete_ticket(&self, title: u64, id: u64) -> io::Result<()> {
        let is_it = |bytes: &Vec<u8>| RawTicket::parse(bytes).is_some_and(|raw| raw.title == title && raw.id == id);
        self.tickets.locked().retain(|bytes| !is_it(bytes));
        Ok(())
    }
    fn install_ticket(&self, ticket: &[u8]) -> io::Result<()> {
        RawTicket::parse(ticket).ok_or_else(|| Failure::TicketUnreadable.io(io::ErrorKind::InvalidData))?;
        self.add_ticket(ticket.to_vec());
        Ok(())
    }
    fn pending_title_ids(&self) -> io::Result<Vec<u64>> {
        Ok(Vec::new())
    }
    fn play_history(&self, each: &mut dyn FnMut(PlayEvent)) -> io::Result<()> {
        let plays = self.plays.locked();
        plays.as_ref().ok_or(io::ErrorKind::Unsupported)?.iter().copied().for_each(each);
        Ok(())
    }
}

impl Installs for HostSystem {
    fn replaces_itself(&self) -> bool {
        self.replaces
    }
    fn await_install(&self) -> io::Result<()> {
        if self.is_behind_home.load(Ordering::Acquire) {
            return Err(Failure::AppInBackground.io(io::ErrorKind::Other));
        }
        Ok(())
    }
    fn begin_install(
        &self,
        package: Package,
        title: u64,
        media: Media,
        mode: InstallMode,
    ) -> io::Result<Box<dyn InstallSink>> {
        self.install_modes.locked().push(mode);
        let existing = {
            let mut titles = self.titles.locked();
            let existing = titles
                .iter()
                .find(|installed| installed.id == title && installed.media == Some(media))
                .map(|installed| installed.version);
            if mode == InstallMode::Replace {
                titles.retain(|installed| installed.id != title || installed.media != Some(media));
            }
            existing
        };
        let is_own = self.own == Some((title, media));
        if mode == InstallMode::Replace && package == Package::Cia && !is_own {
            if media == Media::Sd
                && let Some(root) = &self.saves
            {
                let folder = root.join(title_id::hex(title).to_string());
                if folder.exists() {
                    std::fs::remove_dir_all(&folder)?;
                }
            }
            if media == Media::Nand
                && title_id::is_dsiware(title)
                && let Some(twl_root) = &self.twl_nand
            {
                remove_twl_title(twl_root, title)?;
            }
        }
        self.installed.locked().clear();
        Ok(Box::new(HostInstall {
            titles: self.titles.clone(),
            title: Title { id: title, media: Some(media), ..Title::default() },
            mode,
            installed_version: existing,
            delay: self.install_delay,
            image: self.installed.clone(),
            shelf: self.shelf.clone(),
            tickets: self.tickets.clone(),
            twl_nand: self.twl_nand.clone(),
            is_short: false,
            is_misaligned: false,
        }))
    }
}
