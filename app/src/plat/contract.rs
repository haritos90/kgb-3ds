//! `Plat` as each narrow contract the server asks for.

use super::fs::Archive;
use super::result::from_ctru;
use super::{
    AssertUnwindSafe, Failure, HOME, IO_STACK_BYTES, LISTEN_STACK_BYTES, LockExt, MAIN_CORE, NET_STACK_BYTES,
    NEW_3DS_CORE, Note, Ordering, Plat, PlayEvent, Restart, SERVICE_STACK_BYTES, SOUND_STACK_BYTES,
    STANDING_STACK_BYTES, Ticket, Tracked, am, battery, catch_unwind, clock_mhz, content, dns_servers, http, ip,
    nand_space, panic_text, plays, poll, power, save, sockets, thread, tickets, twl_space, wifi, wifi_bars,
};
use crate::crash;
use crate::language;
use crate::period::HOME_PATIENCE;
use crate::platform::{HomeHold, UpdateStage};
use ctru_sys::{CUR_THREAD_HANDLE, svcGetProcessorID, svcGetThreadPriority};
use server::homebrew::fetch::Trust;
use server::net::waits::{Deadline, Wake, Watch, never};
use server::platform::{
    Answer, Console, ExefsPart, FileRead, Fs, InstallMode, InstallSink, Installs, Internet, Io, Live, Media, Pacing,
    Package, Placement, Power, Radio, Random, Rest, Role, SaveArchive, SaveFormat, Sockets, Space, SysInfo, Threads,
    TicketCopy, Title, Titles, Worker,
};
use server::pump::Budget;
use server::storage::Storage;
use std::io;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::os::fd::RawFd;
use std::sync::Arc;
use std::time::Duration;

impl Threads for Plat {
    fn spawn(&self, worker: Worker, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        let stack = match worker.role() {
            Role::Listen => LISTEN_STACK_BYTES,
            Role::Net => NET_STACK_BYTES,
            Role::Io => IO_STACK_BYTES,
            Role::Service => SERVICE_STACK_BYTES,
            Role::Sound => SOUND_STACK_BYTES,
            Role::Standing => STANDING_STACK_BYTES,
        };
        let notes = self.notes.clone();
        let mut job: thread::Job = Box::new(move || {
            crash::name_thread(worker.as_str());
            if let Err(panic) = catch_unwind(AssertUnwindSafe(work)) {
                notes.locked().push(Note::job_panicked(worker.as_str(), panic_text(panic.as_ref())));
            }
        });
        // Sound prefers Core 2 on New 3DS.
        if worker.role() == Role::Sound && self.core.load(Ordering::Relaxed) == NEW_3DS_CORE {
            match thread::spawn(NEW_3DS_CORE, Plat::priority_on(Role::Sound, NEW_3DS_CORE), stack, job) {
                Ok(()) => {
                    self.placed.store(true, Ordering::Relaxed);
                    return Ok(());
                }
                Err(back) => job = back,
            }
        }
        if matches!(worker.role(), Role::Sound | Role::Standing) {
            let spawned = thread::spawn(MAIN_CORE, Plat::priority_on(worker.role(), MAIN_CORE), stack, job);
            return spawned.map_err(|_| Failure::NoThread.io(io::ErrorKind::Other));
        }
        loop {
            let core = self.core.load(Ordering::Relaxed);
            match thread::spawn(core, Plat::priority_on(worker.role(), core), stack, job) {
                Ok(()) => {
                    self.placed.store(true, Ordering::Relaxed);
                    return Ok(());
                }
                Err(back) => job = back,
            }
            if core == MAIN_CORE || self.placed.load(Ordering::Relaxed) {
                return Err(Failure::NoThread.io(io::ErrorKind::Other));
            }
            self.core.store(MAIN_CORE, Ordering::Relaxed);
        }
    }

    fn placement(&self) -> Option<Placement> {
        let mut priority = 0;
        // SAFETY: the calling thread's pseudo handle and a live local.
        let code = unsafe { svcGetThreadPriority(&raw mut priority, CUR_THREAD_HANDLE) };
        // SAFETY: takes nothing.
        let core = unsafe { svcGetProcessorID() };
        (code >= 0).then_some(Placement { core, priority })
    }
}

impl Sockets for Plat {
    fn listen_sized(&self, port: u16, receive: u32, send: u32) -> io::Result<TcpListener> {
        self.buffers.forget();
        sockets::listen(port, receive, send)
    }

    /// Notes the buffer sizes a listener's connections got.
    fn tune(&self, stream: &TcpStream) {
        self.buffers.note(stream);
    }

    fn readable(&self, fd: RawFd, until: Deadline, wake: Wake<'_>) -> io::Result<bool> {
        Ok(match wake {
            Wake::Prompt => self.poller.wait(fd, poll::IN, until, None),
            Wake::Idle(stop) => {
                self.poller.wait(fd, poll::IN, until, Some(stop.clone())) && !stop.load(Ordering::Acquire)
            }
        })
    }

    fn writable(&self, fd: RawFd, until: Deadline) -> io::Result<bool> {
        Ok(self.poller.wait(fd, poll::OUT, until, None))
    }
}

impl Pacing for Plat {
    fn io(&self) -> Io {
        self.pacing.load()
    }

    fn set_io(&self, io: Io) -> bool {
        // A new buffer size needs a new listening socket.
        if self.pacing.store(&io) {
            self.relisten.store(true, Ordering::Relaxed);
            self.buffers.forget();
        }
        self.poller.rest(io.poll_rest_us);
        true
    }

    fn is_relistening(&self) -> bool {
        self.relisten.load(Ordering::Relaxed)
    }

    fn socket_buffers(&self) -> Option<(u32, u32)> {
        let buffers = &self.buffers;
        Some((buffers.receive_bytes.load(Ordering::Relaxed), buffers.send_bytes.load(Ordering::Relaxed)))
    }

    fn upload_budget(&self) -> Arc<Budget> {
        self.budget.clone()
    }
}

impl Console for Plat {
    fn clock_mhz(&self) -> u32 {
        clock_mhz(self.is_new_3ds)
    }

    fn wifi_bars(&self) -> u8 {
        wifi_bars()
    }

    fn radio(&self) -> Radio {
        wifi::radio()
    }

    /// The System screen's own reading.
    fn live(&self) -> Option<Live> {
        let live = Plat::readings(self);
        Some(Live { cores: live.cores, ram: live.memory.heap, mhz: live.mhz, network: live.network, heat: live.heat })
    }

    fn cached_ip(&self) -> Option<Ipv4Addr> {
        self.status.ip().parse().ok()
    }

    fn info(&self) -> SysInfo {
        let battery = battery(self.has_mcu);
        SysInfo {
            model: language::text(self.model).to_string(),
            is_new_3ds: self.is_new_3ds,
            firmware: self.firmware.clone(),
            ip: ip(),
            battery: battery.level,
            is_charging: battery.is_charging,
            wifi: wifi_bars(),
            nand: nand_space(),
            twl: None,
        }
    }

    fn twl_space(&self) -> Option<Space> {
        twl_space()
    }

    fn is_ending(&self) -> bool {
        power::is_ending()
    }

    fn power(&self, action: Power) -> io::Result<()> {
        let mut slot = self.power.locked();
        if slot.is_some() {
            return Err(Failure::AlreadyClosing.io(io::ErrorKind::AlreadyExists));
        }
        *slot = Some(action);
        Ok(())
    }
}

impl Random for Plat {
    fn secret(&self, buffer: &mut [u8]) -> io::Result<()> {
        let Some(ps) = &self.ps else { return Err(Failure::RandomUnavailable.io(io::ErrorKind::Unsupported)) };
        let drawn = ps.generate_random_bytes(buffer).map_err(from_ctru);
        if let Err(error) = &drawn
            && !self.is_random_failing.swap(true, Ordering::Relaxed)
        {
            self.notes.locked().push(Note::random_failed(error));
        }
        drawn
    }
}

impl Internet for Plat {
    fn fetch(
        &self,
        url: &str,
        trust: Trust,
        read: &mut dyn FnMut(&mut dyn io::Read) -> io::Result<u64>,
    ) -> io::Result<u64> {
        http::Client::new(self).get(url, trust, &never, |body| read(body)).map_err(io::Error::other)?
    }

    fn handshake(&self, url: &str, trust: Trust) -> io::Result<Duration> {
        http::Client::new(self).handshake(url, trust).map_err(io::Error::other)
    }

    fn link(
        &self,
        url: &str,
        trust: Trust,
        rest: Option<&Rest>,
        watch: &Watch<'_>,
        take: &mut dyn FnMut(Answer<'_>) -> io::Result<u64>,
    ) -> io::Result<u64> {
        http::Client::new(self).link(url, trust, ip().parse().ok(), rest, watch, take).map_err(io::Error::other)?
    }

    fn dns_servers(&self) -> Vec<SocketAddrV4> {
        dns_servers()
    }
}

impl Titles for Plat {
    fn own_title(&self) -> Option<(u64, Media)> {
        self.own
    }

    fn own_program(&self) -> Option<String> {
        super::loader::own_program()
    }

    /// Named where read; the first caller lists for everyone.
    fn titles(&self, _reads_names: bool) -> io::Result<Vec<Title>> {
        self.read_titles(<[Title]>::to_vec)
    }

    fn with_titles(&self, read: &mut dyn FnMut(&[Title])) -> io::Result<()> {
        self.read_titles(read)
    }

    fn installed_version(&self, title: u64, media: Media) -> Option<u16> {
        am::version(title, media).ok()
    }

    fn read_version(&self, title: u64, media: Media) -> io::Result<Option<u16>> {
        am::version_if_there(title, media)
    }

    fn listed(&self, read: &mut dyn FnMut(&[Title])) -> bool {
        self.titles.with_now(|all| read(all)).is_some()
    }

    fn listed_on_sd(&self, read: &mut dyn FnMut(&[Title])) -> bool {
        self.titles.with_known_now(|all, _| read(all)).is_some()
    }

    fn forget_titles(&self) {
        self.titles.forget();
    }

    fn reading_titles(&self) -> usize {
        self.titles.reading()
    }

    fn is_reading_title(&self, id: u64, media: Media) -> bool {
        self.titles.is_reading(id, media)
    }

    fn tickets(&self, titles: &[u64]) -> Vec<Ticket> {
        let (read, unread) = tickets::tickets(titles);
        if let Some(why) = unread {
            self.notes.locked().push(why.note());
        }
        read
    }

    fn ticket_titles(&self) -> io::Result<Vec<u64>> {
        tickets::titles()
    }

    fn ticket_copy(&self, title: u64, id: u64) -> io::Result<TicketCopy> {
        tickets::copy(title, id)
    }

    fn delete_ticket(&self, title: u64, id: u64) -> io::Result<()> {
        tickets::delete(title, id)
    }

    fn ticket_ids(&self, title: u64) -> io::Result<Vec<u64>> {
        tickets::ids(title)
    }

    fn pending_title_ids(&self) -> io::Result<Vec<u64>> {
        am::pending_ids()
    }

    fn pending_on(&self, media: Media) -> io::Result<Vec<u64>> {
        am::pending_on(media)
    }

    fn ticket_export(&self, title: u64, id: u64) -> io::Result<Vec<u8>> {
        tickets::export(title, id)
    }

    /// HOME waits, as for every install.
    fn install_ticket(&self, ticket: &[u8]) -> io::Result<()> {
        let _home = hold_home()?;
        am::install_ticket(ticket)
    }

    fn play_history(&self, each: &mut dyn FnMut(PlayEvent)) -> io::Result<()> {
        plays::history(each)
    }

    fn delete_title(&self, id: u64, media: Media) -> io::Result<()> {
        if self.own.is_some_and(|(own, _)| own == id) {
            return Err(Failure::RunningAppDelete.io(io::ErrorKind::PermissionDenied));
        }
        am::delete(id, media)?;
        self.touch(id, media);
        Ok(())
    }

    fn open_save(&self, title: u64, media: Media) -> io::Result<Box<dyn SaveArchive>> {
        save::open(title, media)
    }

    fn save_format(&self, title: u64, media: Media) -> io::Result<SaveFormat> {
        save::format_info(title, media)
    }

    fn format_save(&self, title: u64, media: Media, format: SaveFormat) -> io::Result<()> {
        save::format(title, media, format)
    }

    fn open_twl_nand(&self) -> io::Result<Arc<dyn Fs>> {
        Ok(Arc::new(Archive::open_on(Storage::TwlNand)?))
    }

    fn open_exefs(&self, title: u64, media: Media, part: ExefsPart) -> io::Result<Box<dyn FileRead>> {
        content::open_exefs(title, media, part)
    }

    fn delete_secure_value(&self, title: u64) -> io::Result<bool> {
        save::delete_secure_value(title)
    }
}

/// HOME kept away, or why it is not.
fn hold_home() -> io::Result<HomeHold<'static>> {
    HOME.hold(HOME_PATIENCE).map_err(|failure| failure.io(io::ErrorKind::Other))
}

impl Installs for Plat {
    fn replaces_itself(&self) -> bool {
        self.own.is_some()
    }

    fn await_install(&self) -> io::Result<()> {
        hold_home().map(drop)
    }

    fn begin_install(
        &self,
        package: Package,
        title: u64,
        media: Media,
        mode: InstallMode,
    ) -> io::Result<Box<dyn InstallSink>> {
        let own = package == Package::Cia && self.own.is_some_and(|(id, _)| id == title);
        let start = if own {
            am::Start::Keep
        } else if package == Package::Cia && media == Media::Sd && mode == InstallMode::Overwrite {
            am::Start::Overwrite
        } else {
            am::Start::Replace
        };
        let home = hold_home()?;
        let sink = am::begin(package, title, media, start);
        let listed = (package == Package::Cia).then_some((title, media));
        // Only a delete removes the old build right away.
        if listed.is_some() && start == am::Start::Replace {
            self.touch(title, media);
        }
        sink.map(|inner| {
            Box::new(Tracked {
                inner: Some(inner),
                listing: self.titles.clone(),
                names: self.names.clone(),
                title: listed,
                plat: self.me(),
                restart: own.then(|| {
                    self.stage.store(UpdateStage::Updating);
                    Restart { power: self.power.clone(), notes: self.notes.clone(), stage: self.stage.clone() }
                }),
                _home: home,
            }) as Box<dyn InstallSink>
        })
    }
}
