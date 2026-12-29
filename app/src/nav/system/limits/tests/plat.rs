//! Test platform supporting live wrapper deletion and relisting.

use std::io;
use std::net::{Ipv4Addr, TcpStream};
use std::os::fd::RawFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use server::clock::{Change, Reading};
use server::firm::Luma;
use server::homebrew::fetch::Trust;
use server::loader::Message;
use server::lock::LockExt;
use server::music::player::Output;
use server::net::waits::{Deadline, Wake, Watch};
use server::platform::{
    Answer, Console, ExefsPart, FileRead, Fs, InstallMode, InstallSink, Installs, Internet, Io, Media, Pacing, Package,
    PlayEvent, Power, Random, Rest, SaveArchive, SaveFormat, Sockets, Space, SysInfo, Threads, Ticket, TicketCopy,
    Title, Titles, Worker,
};
use server::state::{Note, State};
use server::storage::joined::Storages;
use server::storage::{GameCardSlot, Storage};
use server::time::Formats;
use server::titles::contents::Content;
use server::titles::listing::Listing;
use ui::model::{Facts, Icon, Tab, Touch};

use super::populate_listing;
use crate::app::App;
use crate::platform::{
    Battery, Camera, Download, Failed, Fixed, Inserted, Known, Pattern, Platform, Readings, Section, Slow, UpdateStage,
};
use crate::tests::{Bench, Fake, answered, card};
use crate::whole::FsExt;

/// Fake console wrapper that deletes from `HostSystem` and relists.
pub(super) struct LivePlat {
    pub(super) fake: Arc<Fake>,
    pub(super) sd: Arc<dyn Fs>,
    pub(super) fail_delete: AtomicBool,
    pub(super) defer_recheck: AtomicBool,
}

impl LivePlat {
    /// Seeds titles, writes SD ROMs, and lists them.
    pub(super) fn seed(&self, titles: &[Title]) {
        for title in titles {
            self.fake.host.add_title(title.clone());
        }
        for title in titles {
            if let Some(starts) = title.starts.as_deref()
                && starts.is_there == Some(true)
                && !starts.path.is_empty()
            {
                self.sd.mkdirs(server::paths::parent(&starts.path)).unwrap();
                self.sd.write_all(&starts.path, b"rom-payload").unwrap();
            }
        }
        self.sync_listing();
    }

    /// Rebuilds the cached title listing from current `HostSystem` titles.
    pub(super) fn sync_listing(&self) {
        let titles = self.fake.host.titles(false).unwrap();
        self.fake.listing().forget();
        populate_listing(self.fake.listing(), self.sd.as_ref(), &titles, false);
    }
}

/// Starts a bench on `Tab::System` backed by `LivePlat`.
pub(super) fn live_bench(name: &str) -> (Bench, Arc<LivePlat>) {
    live_bench_with(name, None)
}

/// Starts a System bench with an optional running title.
pub(super) fn live_bench_with(name: &str, own: Option<(u64, Media)>) -> (Bench, Arc<LivePlat>) {
    let sd = card(name);
    sd.mkdirs(server::card::dirs::APP).unwrap();
    answered().save(sd.as_ref(), Formats::default()).unwrap();
    let mut fake = Fake::new();
    fake.host.own = own;
    let fake = Arc::new(fake);
    let plat = Arc::new(LivePlat {
        fake: fake.clone(),
        sd: sd.clone(),
        fail_delete: AtomicBool::new(false),
        defer_recheck: AtomicBool::new(false),
    });
    let mut bench = Bench::with(App::new(plat.clone(), sd), fake);
    bench.tap(Touch::Tab(Tab::System));
    (bench, plat)
}

impl Threads for LivePlat {
    fn spawn(&self, worker: Worker, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        self.fake.spawn(worker, work)
    }
}

impl Sockets for LivePlat {
    fn tune(&self, stream: &TcpStream) {
        self.fake.tune(stream);
    }

    fn readable(&self, fd: RawFd, until: Deadline, wake: Wake<'_>) -> io::Result<bool> {
        self.fake.readable(fd, until, wake)
    }

    fn writable(&self, fd: RawFd, until: Deadline) -> io::Result<bool> {
        self.fake.writable(fd, until)
    }
}

impl Pacing for LivePlat {
    fn io(&self) -> Io {
        self.fake.io()
    }

    fn set_io(&self, io: Io) -> bool {
        self.fake.set_io(io)
    }

    fn is_relistening(&self) -> bool {
        self.fake.is_relistening()
    }
}

impl Console for LivePlat {
    fn info(&self) -> SysInfo {
        self.fake.info()
    }

    fn cached_ip(&self) -> Option<Ipv4Addr> {
        self.fake.cached_ip()
    }

    fn wifi_bars(&self) -> u8 {
        self.fake.wifi_bars()
    }

    fn clock_mhz(&self) -> u32 {
        self.fake.clock_mhz()
    }

    fn power(&self, action: Power) -> io::Result<()> {
        self.fake.power(action)
    }
}

impl Random for LivePlat {
    fn secret(&self, buffer: &mut [u8]) -> io::Result<()> {
        self.fake.secret(buffer)
    }

    fn random(&self, buffer: &mut [u8]) {
        self.fake.random(buffer);
    }
}

impl Internet for LivePlat {
    fn link(
        &self,
        url: &str,
        trust: Trust,
        rest: Option<&Rest>,
        watch: &Watch<'_>,
        take: &mut dyn FnMut(Answer<'_>) -> io::Result<u64>,
    ) -> io::Result<u64> {
        self.fake.link(url, trust, rest, watch, take)
    }
}

impl Titles for LivePlat {
    fn own_title(&self) -> Option<(u64, Media)> {
        self.fake.own_title()
    }

    fn own_program(&self) -> Option<String> {
        self.fake.own_program()
    }

    fn titles(&self, reads_names: bool) -> io::Result<Vec<Title>> {
        self.fake.titles(reads_names)
    }

    fn listed(&self, read: &mut dyn FnMut(&[Title])) -> bool {
        self.fake.listed(read)
    }

    fn forget_titles(&self) {
        self.fake.listing().forget();
    }

    fn delete_title(&self, id: u64, media: Media) -> io::Result<()> {
        self.fake.guard.check("Titles::delete_title");
        self.fake.pause.pass();
        self.fake.deleted.locked().push(id);
        if self.fail_delete.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Unsupported.into());
        }
        self.fake.host.delete_title(id, media)
    }

    fn play_history(&self, each: &mut dyn FnMut(PlayEvent)) -> io::Result<()> {
        self.fake.play_history(each)
    }

    fn open_save(&self, title: u64, media: Media) -> io::Result<Box<dyn SaveArchive>> {
        self.fake.open_save(title, media)
    }

    fn save_format(&self, title: u64, media: Media) -> io::Result<SaveFormat> {
        self.fake.save_format(title, media)
    }

    fn format_save(&self, title: u64, media: Media, format: SaveFormat) -> io::Result<()> {
        self.fake.format_save(title, media, format)
    }

    fn open_twl_nand(&self) -> io::Result<Arc<dyn Fs>> {
        self.fake.open_twl_nand()
    }

    fn delete_secure_value(&self, title: u64) -> io::Result<bool> {
        self.fake.delete_secure_value(title)
    }

    fn open_exefs(&self, title: u64, media: Media, part: ExefsPart) -> io::Result<Box<dyn FileRead>> {
        self.fake.open_exefs(title, media, part)
    }

    fn tickets(&self, titles: &[u64]) -> Vec<Ticket> {
        self.fake.tickets(titles)
    }

    fn ticket_titles(&self) -> io::Result<Vec<u64>> {
        self.fake.ticket_titles()
    }

    fn ticket_copy(&self, title: u64, id: u64) -> io::Result<TicketCopy> {
        self.fake.ticket_copy(title, id)
    }

    fn ticket_ids(&self, title: u64) -> io::Result<Vec<u64>> {
        self.fake.ticket_ids(title)
    }

    fn pending_title_ids(&self) -> io::Result<Vec<u64>> {
        self.fake.pending_title_ids()
    }

    fn delete_ticket(&self, title: u64, id: u64) -> io::Result<()> {
        self.fake.delete_ticket(title, id)
    }

    fn install_ticket(&self, ticket: &[u8]) -> io::Result<()> {
        self.fake.install_ticket(ticket)
    }
}

impl Installs for LivePlat {
    fn replaces_itself(&self) -> bool {
        self.fake.replaces_itself()
    }

    fn await_install(&self) -> io::Result<()> {
        self.fake.await_install()
    }

    fn begin_install(
        &self,
        package: Package,
        title: u64,
        media: Media,
        mode: InstallMode,
    ) -> io::Result<Box<dyn InstallSink>> {
        self.fake.begin_install(package, title, media, mode)
    }
}

impl Platform for LivePlat {
    fn is_new_3ds(&self) -> bool {
        self.fake.is_new_3ds()
    }

    fn model(&self) -> &str {
        self.fake.model()
    }

    fn firmware(&self) -> &str {
        self.fake.firmware()
    }

    fn problems(&self) -> &[Note] {
        self.fake.problems()
    }

    fn set_verbose(&self, is_on: bool) {
        self.fake.set_verbose(is_on);
    }

    fn has_random(&self) -> bool {
        self.fake.has_random()
    }

    fn take_relisten(&self) -> bool {
        self.fake.take_relisten()
    }

    fn battery(&self) -> Battery {
        self.fake.battery()
    }

    fn battery_mah(&self) -> u32 {
        self.fake.battery_mah()
    }

    fn readings(&self) -> Readings {
        self.fake.readings()
    }

    fn ip(&self) -> String {
        self.fake.ip()
    }

    fn nand_space(&self) -> Option<Space> {
        self.fake.nand_space()
    }

    fn default_formats(&self) -> Formats {
        self.fake.default_formats()
    }

    fn luma(&self) -> Option<Luma> {
        self.fake.luma()
    }

    fn update_stage(&self) -> UpdateStage {
        self.fake.update_stage()
    }

    fn set_motion(&self, is_on: bool) {
        self.fake.set_motion(is_on);
    }

    fn listing(&self) -> &Listing {
        self.fake.listing()
    }

    fn recheck_games(&self) {
        if !self.defer_recheck.load(Ordering::Acquire) {
            self.sync_listing();
        }
    }

    fn reread_facts(&self) {
        self.fake.reread_facts();
    }

    fn load_titles(self: Arc<Self>, state: &Arc<State>, storages: &Arc<Storages>) {
        self.fake.clone().load_titles(state, storages);
    }

    fn icon_language(&self) -> usize {
        self.fake.icon_language()
    }

    fn game_card(&self) -> Option<Arc<Inserted>> {
        self.fake.game_card()
    }

    fn card_stamp(&self) -> u32 {
        self.fake.card_stamp()
    }

    fn game_card_files(&self) -> GameCardSlot {
        self.fake.game_card_files()
    }

    fn open_storage(&self, storage: Storage) -> io::Result<Arc<dyn Fs>> {
        self.fake.open_storage(storage)
    }

    fn large_icon(&self, id: u64, media: Media) -> Option<Icon> {
        self.fake.large_icon(id, media)
    }

    fn icon_file(&self, id: u64, media: Media) -> io::Result<Vec<u8>> {
        self.fake.icon_file(id, media)
    }

    fn banner_file(&self, id: u64, media: Media) -> io::Result<Vec<u8>> {
        self.fake.banner_file(id, media)
    }

    fn ncch_head(&self, id: u64, media: Media) -> io::Result<Vec<u8>> {
        self.fake.ncch_head(id, media)
    }

    fn contents(&self, id: u64, media: Media) -> Option<Vec<Content>> {
        self.fake.contents(id, media)
    }

    fn extdata_id(&self, id: u64, media: Media) -> Option<u64> {
        self.fake.extdata_id(id, media)
    }

    fn pending_titles(&self) -> io::Result<u32> {
        self.fake.pending_titles()
    }

    fn clear_pending_titles(&self) -> io::Result<()> {
        self.fake.clear_pending_titles()
    }

    fn remove_stale_tickets(&self, title: u64) -> io::Result<usize> {
        self.fake.remove_stale_tickets(title)
    }

    fn cert_chain(&self) -> io::Result<Vec<u8>> {
        self.fake.cert_chain()
    }

    fn read_clocks(&self) -> io::Result<Reading> {
        self.fake.read_clocks()
    }

    fn system_time(&self) -> i64 {
        self.fake.system_time()
    }

    fn change_clocks(&self, changes: &[Change], planned: Instant) -> Result<(), Failed> {
        self.fake.change_clocks(changes, planned)
    }

    fn fixed(&self) -> Fixed {
        self.fake.fixed()
    }

    fn unread_fixed(&self) -> Fixed {
        self.fake.unread_fixed()
    }

    fn read_slow(&self) -> Slow {
        self.fake.read_slow()
    }

    fn unread_slow(&self) -> Slow {
        self.fake.unread_slow()
    }

    fn facts(&self, fixed: &Fixed, slow: &Slow, section: Section, shows_ids: bool, known: &Known) -> Facts {
        self.fake.facts(fixed, slow, section, shows_ids, known)
    }

    fn downloads(&self, trust: Trust) -> Box<dyn Download + '_> {
        self.fake.downloads(trust)
    }

    fn tell_homebrew_loader(&self, messages: &[Message]) -> io::Result<()> {
        self.fake.tell_homebrew_loader(messages)
    }

    fn runs_as_homebrew(&self) -> bool {
        self.fake.runs_as_homebrew()
    }

    fn want_led(&self, pattern: &Pattern) {
        self.fake.want_led(pattern);
    }

    fn open_camera(&self) -> io::Result<Box<dyn Camera>> {
        Platform::open_camera(self.fake.as_ref())
    }

    fn open_sound(&self) -> io::Result<Box<dyn Output>> {
        self.fake.open_sound()
    }

    fn stay_connected(&self, is_on: bool) {
        self.fake.stay_connected(is_on);
    }

    fn has_power(&self) -> bool {
        self.fake.has_power()
    }
}
