//! The fake console's titles, tickets and installs.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::ThreadId;

use server::failure::Failure;
use server::lock::LockExt;
use server::platform::{
    ExefsPart, FileRead, Fs, InstallMode, InstallSink, Installs, Media, Package, PlayEvent, SaveArchive, SaveFormat,
    Ticket, TicketCopy, Title, Titles,
};
use ui::model::Icon;

use super::Fake;
use super::loader::Held;

/// Mock certificate chain, icons, and recheck tracking for wrapper tests.
#[derive(Default)]
pub struct WrapMocks {
    pub cert_chain: Mutex<Option<Vec<u8>>>,
    pub large_icons: Mutex<Vec<(u64, Icon)>>,
    pub icon_reads: Mutex<Vec<(u64, ThreadId)>>,
    pub close_on_icon: Mutex<Option<Arc<server::state::State>>>,
    pub close_on_install: Mutex<Option<(u64, Arc<server::state::State>)>>,
    pub rechecks: AtomicUsize,
}

impl WrapMocks {
    pub(super) fn large_icon(&self, id: u64) -> Option<Icon> {
        self.icon_reads.locked().push((id, std::thread::current().id()));
        if let Some(state) = self.close_on_icon.locked().as_ref() {
            state.begin_closing();
        }
        self.large_icons.locked().iter().find(|(title, _)| *title == id).map(|(_, icon)| icon.clone())
    }

    pub(super) fn cert_chain(&self) -> io::Result<Vec<u8>> {
        self.cert_chain.locked().clone().ok_or_else(|| Failure::CertificatesMissing.io(io::ErrorKind::NotFound))
    }

    pub(super) fn recheck(&self) {
        self.rechecks.fetch_add(1, Ordering::AcqRel);
    }
}

impl Titles for Fake {
    fn own_title(&self) -> Option<(u64, Media)> {
        self.host.own_title()
    }

    fn own_program(&self) -> Option<String> {
        self.host.own_program()
    }

    fn titles(&self, reads_names: bool) -> io::Result<Vec<Title>> {
        self.guard.check("Titles::titles");
        self.host.titles(reads_names)
    }

    fn listed(&self, read: &mut dyn FnMut(&[Title])) -> bool {
        self.host.listed(read)
    }

    fn delete_title(&self, id: u64, _media: Media) -> io::Result<()> {
        self.guard.check("Titles::delete_title");
        self.deleted.locked().push(id);
        Err(io::ErrorKind::Unsupported.into())
    }

    fn play_history(&self, each: &mut dyn FnMut(PlayEvent)) -> io::Result<()> {
        self.guard.check("Titles::play_history");
        let plays = self.plays.locked();
        plays.as_ref().ok_or(io::ErrorKind::Unsupported)?.iter().copied().for_each(each);
        Ok(())
    }

    fn open_save(&self, title: u64, media: Media) -> io::Result<Box<dyn SaveArchive>> {
        self.guard.check("Titles::open_save");
        self.host.open_save(title, media)
    }

    fn save_format(&self, title: u64, media: Media) -> io::Result<SaveFormat> {
        self.host.save_format(title, media)
    }

    fn format_save(&self, title: u64, media: Media, format: SaveFormat) -> io::Result<()> {
        self.host.format_save(title, media, format)
    }

    fn open_twl_nand(&self) -> io::Result<Arc<dyn Fs>> {
        self.host.open_twl_nand()
    }

    fn delete_secure_value(&self, title: u64) -> io::Result<bool> {
        self.host.delete_secure_value(title)
    }

    fn open_exefs(&self, _title: u64, _media: Media, part: ExefsPart) -> io::Result<Box<dyn FileRead>> {
        self.guard.check("Titles::open_exefs");
        let exefs = self.exefs.locked();
        let (_, bytes) = exefs.iter().find(|(held, _)| *held == part).ok_or(io::ErrorKind::NotFound)?;
        Ok(Box::new(Held(bytes.clone())))
    }

    fn tickets(&self, titles: &[u64]) -> Vec<Ticket> {
        self.guard.check("Titles::tickets");
        self.host.tickets(titles)
    }

    fn ticket_titles(&self) -> io::Result<Vec<u64>> {
        self.host.ticket_titles()
    }

    fn ticket_copy(&self, title: u64, id: u64) -> io::Result<TicketCopy> {
        self.host.ticket_copy(title, id)
    }

    fn ticket_ids(&self, title: u64) -> io::Result<Vec<u64>> {
        self.host.ticket_ids(title)
    }

    fn pending_title_ids(&self) -> io::Result<Vec<u64>> {
        self.host.pending_title_ids()
    }

    fn delete_ticket(&self, title: u64, id: u64) -> io::Result<()> {
        self.guard.check("Titles::delete_ticket");
        self.pause.pass();
        self.host.delete_ticket(title, id)
    }

    fn install_ticket(&self, ticket: &[u8]) -> io::Result<()> {
        self.host.install_ticket(ticket)
    }
}

impl Installs for Fake {
    fn replaces_itself(&self) -> bool {
        self.host.replaces_itself()
    }

    fn await_install(&self) -> io::Result<()> {
        self.guard.check("Installs::await_install");
        self.host.await_install()
    }

    fn begin_install(
        &self,
        package: Package,
        title: u64,
        media: Media,
        mode: InstallMode,
    ) -> io::Result<Box<dyn InstallSink>> {
        if let Some((target, state)) = self.wraps.close_on_install.locked().as_ref()
            && *target == title
        {
            state.begin_closing();
        }
        self.host.begin_install(package, title, media, mode)
    }
}

#[test]
fn core_app_types_stay_within_size_budgets() {
    const { assert!(size_of::<crate::app::App>() <= 2048) };
    const { assert!(size_of::<crate::nav::Nav>() <= 2560) };
    const { assert!(size_of::<crate::screen::Screens>() <= 2048) };
}
