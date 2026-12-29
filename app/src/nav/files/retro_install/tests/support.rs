//! Test platform shim with certs, recheck counts, and KCT fixtures.

use std::io;
use std::net::{Ipv4Addr, TcpStream};
use std::os::fd::RawFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use server::clock::{Change, Reading};
use server::firm::Luma;
use server::homebrew::fetch::Trust as CheckTrust;
use server::loader::Message;
use server::music::player::Output;
use server::net::waits::{Deadline, Wake, Watch};
use server::platform::{
    Answer, Console, ExefsPart, FileRead, Fs, InstallMode, InstallSink, Installs, Internet, Io, Media, Named, Pacing,
    Package, PlayEvent, Power, Probed, Random, Rest, SaveArchive, SaveFormat, Sockets, Space, Stage, SysInfo, Threads,
    Ticket, TicketCopy, Title, Titles, Trust, Worker,
};
use server::state::{Note, State};
use server::storage::joined::Storages;
use server::storage::{GameCardSlot, Storage};
use server::time::Formats;
use server::titles::contents::Content;
use server::titles::kept::Build;
use server::titles::listing::{Details, Found, Listing, TitleSource};
use server::wrap::cia::unsigned_cert_chain;
use server::wrap::kct::{EXHEADER_BYTES, FLAG_BLZ_COMPRESSED, FLAG_HAS_EXHEADER_ACDESC, FORMAT_VERSION, MAGIC};
use sha2::{Digest, Sha256};
use ui::model::{Facts, Icon};

use crate::app::App;
use crate::platform::{
    Battery, Camera, Download, Failed, Fixed, Inserted, Known, Pattern, Platform, Readings, Section, Slow, UpdateStage,
};
use crate::tests::{Bench, Fake, answered, card};
use crate::whole::FsExt;

/// Delegates `Platform` to `Fake` while providing certs and counting rechecks.
pub(super) struct CertPlat {
    pub fake: Arc<Fake>,
    pub rechecks: Arc<AtomicUsize>,
    pub with_certs: bool,
}

impl CertPlat {
    /// Builds a bench with console certificates and recheck tracking.
    pub fn bench(name: &str, is_new_3ds: bool, with_certs: bool) -> (Bench, Arc<AtomicUsize>) {
        let sd = card(name);
        sd.mkdirs(server::card::dirs::APP).unwrap();
        answered().save(sd.as_ref(), Formats::default()).unwrap();
        let mut raw = Fake::new();
        raw.is_new_3ds = is_new_3ds;
        let fake = Arc::new(raw);
        let rechecks = Arc::new(AtomicUsize::new(0));
        let plat: Arc<dyn Platform> = Arc::new(CertPlat { fake: fake.clone(), rechecks: rechecks.clone(), with_certs });
        (Bench::with(App::new(plat, sd), fake), rechecks)
    }
}

/// Writes a valid cached `<core>.kct` template into `/3ds/kgb/cores`.
pub(super) fn seed_kct(sd: &dyn Fs, core: &str, systems: &str) {
    let services = ["APT:U", "fs:USER", "ps:ps", "soc:U"];
    let mut exheader = [0u8; EXHEADER_BYTES];
    exheader[0x00D] = 0x03;
    exheader[0x00E..0x010].copy_from_slice(&2u16.to_le_bytes());
    exheader[0x208..0x20C].copy_from_slice(&2u32.to_le_bytes());
    for (slot, service) in services.iter().enumerate() {
        for base in [0x250usize, 0x650usize] {
            let at = base + slot * 8;
            exheader[at..at + service.len()].copy_from_slice(service.as_bytes());
        }
    }
    let meta = format!(
        "core={core}\n\
         core_rev=c0d68b5558324305da54bd5d1a31af66c4b0bf5a\n\
         core_ver=1\n\
         license=GPL-2.0\n\
         ra_rev=25c29457b6d21076e1c79d9b3b07d63945a24301\n\
         sac_services=APT:U,fs:USER,ps:ps,soc:U\n\
         systems={systems}\n"
    );
    let code: Vec<u8> = (0..4096).map(|i| ((i * 29 + 7) % 251) as u8).collect();
    let flags = FLAG_BLZ_COMPRESSED | FLAG_HAS_EXHEADER_ACDESC;
    let mut out = Vec::new();
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&16_384u32.to_le_bytes());
    out.extend_from_slice(&(code.len() as u32).to_le_bytes());
    out.extend_from_slice(&(exheader.len() as u32).to_le_bytes());
    out.extend_from_slice(&(meta.len() as u32).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&Sha256::digest(&code));
    out.extend_from_slice(&Sha256::digest(exheader));
    out.extend_from_slice(meta.as_bytes());
    out.extend_from_slice(&exheader);
    out.extend_from_slice(&code);
    let path = server::wrap::cache_fs::default_kct_path(core).unwrap();
    sd.mkdirs(server::paths::parent(&path)).unwrap();
    sd.write_all(&path, &out).unwrap();
}

struct SeedSource<'a>(&'a [Title]);

impl TitleSource for SeedSource<'_> {
    fn builds(&self, media: Media) -> io::Result<Vec<Build>> {
        Ok(self
            .0
            .iter()
            .filter(|title| title.media == Some(media))
            .map(|title| Build { id: title.id, media, version: title.version, size: title.size })
            .collect())
    }

    fn build(&self, id: u64, media: Media) -> io::Result<Option<Build>> {
        Ok(self.0.iter().find(|title| title.id == id && title.media == Some(media)).map(|title| Build {
            id: title.id,
            media,
            version: title.version,
            size: title.size,
        }))
    }

    fn named(&self, build: &Build) -> io::Result<Named> {
        let title = self
            .0
            .iter()
            .find(|title| title.id == build.id && title.media == Some(build.media))
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        Ok(Named { name: title.name.clone(), ..Named::default() })
    }

    fn details(&self, _build: &Build) -> Details {
        Details::default()
    }
}

/// Seeds `titles` into both `HostSystem` and `Listing`, including `starts`.
pub(super) fn seed_sd_titles(bench: &Bench, titles: &[Title]) {
    let listing = bench.fake.listing();
    listing.forget();
    for title in titles {
        bench.fake.host.add_title(title.clone());
    }
    let source = SeedSource(titles);
    listing.list(&source, None).unwrap();
    while let Some(task) = listing.next() {
        let found = if task.stage == Stage::Named {
            Found::Named(source.named(&task.build).ok())
        } else {
            let starts = titles
                .iter()
                .find(|title| title.id == task.build.id && title.media == Some(task.build.media))
                .and_then(|title| title.starts.as_deref())
                .map(|starts| Probed { path: starts.path.clone(), runner: starts.runner.clone() });
            Found::Details { details: Details::default(), installed: None, starts }
        };
        listing.take(&task, found);
    }
    listing.check_games(Some(bench.app.sd.as_ref()));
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
        self.fake.titles(reads_names)
    }
    fn listed(&self, read: &mut dyn FnMut(&[Title])) -> bool {
        self.fake.listed(read)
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
        self.rechecks.fetch_add(1, Ordering::AcqRel);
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
        self.fake.open_camera()
    }
    fn open_sound(&self) -> io::Result<Box<dyn Output>> {
        self.fake.open_sound()
    }
    fn has_power(&self) -> bool {
        self.fake.has_power()
    }
}
