//! Test platform shim with certs, recheck counts, and KCT fixtures.

use std::io;
use std::net::{Ipv4Addr, TcpStream};
use std::os::fd::RawFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use server::clock::{Change, Reading};
use server::firm::Luma;
use server::homebrew::fetch::Trust as CheckTrust;
use server::loader::Message;
use server::music::player::Output;
use server::net::waits::{Deadline, Wake, Watch};
use server::platform::{
    Answer, Console, ExefsPart, FileRead, Fs, InstallMode, InstallSink, Installs, Internet, Io, Media, Pacing, Package,
    PlayEvent, Power, Random, Rest, SaveArchive, SaveFormat, Sockets, Space, Stage, SysInfo, Threads, Ticket,
    TicketCopy, Title, Titles, Trust, Worker,
};
use server::state::{Note, State};
use server::storage::joined::Storages;
use server::storage::{GameCardSlot, Storage};
use server::time::Formats;
use server::titles::contents::Content;
use server::titles::listing::Listing;
use server::wrap::cia::unsigned_cert_chain;
use ui::model::{Facts, Icon};

use crate::app::App;
use crate::platform::{
    Battery, Camera, Download, Failed, Fixed, Inserted, Known, Pattern, Platform, Readings, Section, Slow, UpdateStage,
};
use crate::tests::{Bench, Fake, Gate, answered, card};
use crate::whole::FsExt;

/// Shared latches and counters controlling `CertPlat` worker timing.
#[derive(Clone)]
pub(super) struct PlatHooks {
    pub rechecks: Arc<AtomicUsize>,
    pub titles_gate: Arc<Gate>,
    pub cert_gate: Arc<Gate>,
    pub recheck_gate: Arc<Gate>,
    pub unread_on_forget: Arc<AtomicBool>,
    pub was_forgotten: Arc<AtomicBool>,
}

impl PlatHooks {
    fn new() -> PlatHooks {
        PlatHooks {
            rechecks: Arc::new(AtomicUsize::new(0)),
            titles_gate: Arc::new(Gate::open()),
            cert_gate: Arc::new(Gate::open()),
            recheck_gate: Arc::new(Gate::open()),
            unread_on_forget: Arc::new(AtomicBool::new(false)),
            was_forgotten: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// Delegates `Platform` to `Fake` while providing certs and hooks.
pub(super) struct CertPlat {
    pub fake: Arc<Fake>,
    pub hooks: PlatHooks,
    pub with_certs: bool,
}

impl CertPlat {
    /// Builds a bench with console certificates and recheck tracking.
    pub fn bench(name: &str, is_new_3ds: bool, with_certs: bool) -> (Bench, Arc<AtomicUsize>) {
        let (bench, hooks) = CertPlat::bench_with_hooks(name, is_new_3ds, with_certs);
        (bench, hooks.rechecks)
    }

    /// Builds a bench with gates and hooks for worker races.
    pub fn bench_with_hooks(name: &str, is_new_3ds: bool, with_certs: bool) -> (Bench, PlatHooks) {
        let sd = card(name);
        sd.mkdirs(server::card::dirs::APP).unwrap();
        answered().save(sd.as_ref(), Formats::default()).unwrap();
        let mut raw = Fake::new();
        raw.is_new_3ds = is_new_3ds;
        let fake = Arc::new(raw);
        let hooks = PlatHooks::new();
        let plat: Arc<dyn Platform> = Arc::new(CertPlat { fake: fake.clone(), hooks: hooks.clone(), with_certs });
        let app = App::new(plat, sd).with_core_source(crate::tests::cores::CORES_TEST_URL, None);
        (Bench::with(app, fake), hooks)
    }
}

impl Threads for CertPlat {
    fn spawn(&self, worker: Worker, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        self.fake.spawn(worker, work)
    }
}

impl Sockets for CertPlat {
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

impl Pacing for CertPlat {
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

impl Console for CertPlat {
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

impl Random for CertPlat {
    fn secret(&self, buffer: &mut [u8]) -> io::Result<()> {
        self.fake.secret(buffer)
    }
    fn random(&self, buffer: &mut [u8]) {
        self.fake.random(buffer);
    }
}

impl Internet for CertPlat {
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

impl Titles for CertPlat {
    fn own_title(&self) -> Option<(u64, Media)> {
        self.fake.own_title()
    }
    fn own_program(&self) -> Option<String> {
        self.fake.own_program()
    }
    fn titles(&self, reads_names: bool) -> io::Result<Vec<Title>> {
        self.hooks.titles_gate.pass();
        let mut titles = self.fake.titles(reads_names)?;
        if self.hooks.unread_on_forget.load(Ordering::Acquire) && self.hooks.was_forgotten.load(Ordering::Acquire) {
            for title in &mut titles {
                if title.media == Some(Media::Sd) {
                    title.stage = Stage::Listed;
                    title.starts = None;
                }
            }
        }
        Ok(titles)
    }
    fn listed(&self, read: &mut dyn FnMut(&[Title])) -> bool {
        self.fake.listed(read)
    }
    fn forget_titles(&self) {
        self.fake.host.forget_titles();
        self.hooks.was_forgotten.store(true, Ordering::Release);
        if self.hooks.unread_on_forget.load(Ordering::Acquire) {
            self.fake.listing().forget();
        }
    }
    fn delete_title(&self, id: u64, media: Media) -> io::Result<()> {
        self.fake.delete_title(id, media)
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

impl Installs for CertPlat {
    fn replaces_itself(&self) -> bool {
        self.fake.replaces_itself()
    }
    fn await_install(&self) -> io::Result<()> {
        self.fake.await_install()
    }
    fn begin_install(
        &self,
        package: Package,
        title_id: u64,
        media: Media,
        mode: InstallMode,
    ) -> io::Result<Box<dyn InstallSink>> {
        self.fake.begin_install(package, title_id, media, mode)
    }
}

impl Platform for CertPlat {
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
        self.hooks.rechecks.fetch_add(1, Ordering::AcqRel);
        self.hooks.recheck_gate.pass();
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
        self.hooks.cert_gate.pass();
        if self.with_certs { Ok(unsigned_cert_chain()) } else { self.fake.cert_chain() }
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
    fn downloads(&self, trust: CheckTrust) -> Box<dyn Download + '_> {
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
    fn has_power(&self) -> bool {
        self.fake.has_power()
    }
}
