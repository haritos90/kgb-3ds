//! `Plat` as the platform the screens ask.

use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use server::clock::{Change, Reading};
use server::failure::Failure;
use server::firm::Luma;
use server::homebrew::fetch::Trust;
use server::loader::Message;
use server::lock::LockExt;
use server::music::player::Output;
use server::platform::{Fs, Media, Space};
use server::state::{Note, State};
use server::storage::joined::Storages;
use server::storage::{GameCardSlot, Storage};
use server::time::Formats;
use server::titles::contents::Content;
use server::titles::listing::Listing;
use ui::model::{Facts, Icon};

use super::fs::Archive;
use super::result::from_ctru;
use super::sound::Sound;
use super::{Plat, am, camera, certs, clock, diag, http, led, loader, luma, motion, nand_space, pxi, tickets, wifi};
use crate::language;
use crate::platform::{
    Battery, Camera, Download, Failed, Fixed, Inserted, Known, Pattern, Platform, Readings, Section, Slow, UpdateStage,
};

impl Platform for Plat {
    fn set_led(&self, pattern: &Pattern) -> io::Result<()> {
        if self.has_mcu { led::show(pattern) } else { Err(io::ErrorKind::Unsupported.into()) }
    }

    fn open_sound(&self) -> io::Result<Box<dyn Output>> {
        Ok(Box::new(Sound::open()?))
    }

    fn is_lid_closed(&self) -> bool {
        !self.is_lid_open()
    }

    fn refresh_lid_now(&self) -> Option<bool> {
        Plat::refresh_lid_now(self)
    }

    fn has_headphones(&self) -> bool {
        super::sound::has_headphones()
    }

    fn region(&self) -> Option<u8> {
        self.region
    }

    fn stay_connected(&self, is_on: bool) {
        wifi::stay_connected(is_on);
    }

    fn is_new_3ds(&self) -> bool {
        self.is_new_3ds
    }

    fn model(&self) -> &str {
        language::text(self.model)
    }

    fn firmware(&self) -> &str {
        &self.firmware
    }

    fn problems(&self) -> &[Note] {
        &self.problems
    }

    fn set_verbose(&self, is_on: bool) {
        self.is_verbose.store(is_on, Ordering::Relaxed);
    }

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

    fn has_random(&self) -> bool {
        self.ps.is_some() && !self.is_random_failing.load(Ordering::Relaxed)
    }

    fn clear_relisten(&self) {
        self.relisten.store(false, Ordering::Relaxed);
    }

    fn battery(&self) -> Battery {
        self.status.battery()
    }

    fn battery_mah(&self) -> u32 {
        self.battery_mah
    }

    fn readings(&self) -> Readings {
        Plat::readings(self)
    }

    fn ip(&self) -> String {
        self.status.ip()
    }

    fn nand_space(&self) -> Option<Space> {
        nand_space()
    }

    fn default_formats(&self) -> Formats {
        self.default_formats
    }

    fn luma(&self) -> Option<Luma> {
        luma()
    }

    fn update_stage(&self) -> UpdateStage {
        Plat::update_stage(self)
    }

    fn set_motion(&self, is_on: bool) {
        motion::set(is_on);
    }

    fn listing(&self) -> &Listing {
        &self.titles
    }

    fn recheck_games(&self) {
        Plat::recheck_games(self);
    }

    fn reread_facts(&self) {
        Plat::reread_facts(self);
    }

    fn load_titles(self: Arc<Self>, state: &Arc<State>, storages: &Arc<Storages>) {
        Plat::load_titles(&self, state, storages);
    }

    fn icon_language(&self) -> usize {
        Plat::icon_language(self)
    }

    fn game_card(&self) -> Option<Arc<Inserted>> {
        Plat::game_card(self)
    }

    fn card_stamp(&self) -> u32 {
        Plat::card_stamp(self)
    }

    fn game_card_files(&self) -> GameCardSlot {
        Plat::game_card_files(self)
    }

    fn open_storage(&self, storage: Storage) -> io::Result<Arc<dyn Fs>> {
        Archive::open_on(storage).map(|archive| Arc::new(archive) as Arc<dyn Fs>)
    }

    fn large_icon(&self, id: u64, media: Media) -> Option<Icon> {
        am::large_icon(id, media)
    }

    fn icon_file(&self, id: u64, media: Media) -> io::Result<Vec<u8>> {
        am::icon_file(id, media)
    }

    fn banner_file(&self, id: u64, media: Media) -> io::Result<Vec<u8>> {
        am::banner_file(id, media)
    }

    fn ncch_head(&self, id: u64, media: Media) -> io::Result<Vec<u8>> {
        pxi::ncch_head(id, media)
    }

    fn contents(&self, id: u64, media: Media) -> Option<Vec<Content>> {
        am::contents(id, media)
    }

    fn extdata_id(&self, id: u64, media: Media) -> Option<u64> {
        am::extdata_id(id, media)
    }

    fn pending_titles(&self) -> io::Result<u32> {
        am::pending()
    }

    fn clear_pending_titles(&self) -> io::Result<()> {
        am::clear_pending()
    }

    fn remove_stale_tickets(&self, title: u64) -> io::Result<usize> {
        tickets::remove_stale(title)
    }

    fn cert_chain(&self) -> io::Result<Vec<u8>> {
        certs::chain()
    }

    fn read_clocks(&self) -> io::Result<Reading> {
        clock::read()
    }

    fn system_time(&self) -> i64 {
        clock::system_time()
    }

    fn change_clocks(&self, changes: &[Change], planned: Instant) -> Result<(), Failed> {
        clock::apply(changes, planned)
    }

    fn fixed(&self) -> Fixed {
        Plat::fixed(self)
    }

    fn unread_fixed(&self) -> Fixed {
        diag::unread_fixed()
    }

    fn read_slow(&self) -> Slow {
        diag::read_slow()
    }

    fn unread_slow(&self) -> Slow {
        diag::unread_slow()
    }

    fn facts(&self, fixed: &Fixed, slow: &Slow, section: Section, shows_ids: bool, known: &Known) -> Facts {
        Plat::facts(self, fixed, slow, section, shows_ids, known)
    }

    fn downloads(&self, trust: Trust) -> Box<dyn Download + '_> {
        Box::new(http::Downloads { client: http::Client::new(self), trust })
    }

    fn tell_homebrew_loader(&self, messages: &[Message]) -> io::Result<()> {
        loader::tell(messages)
    }

    fn runs_as_homebrew(&self) -> bool {
        loader::runs_as_homebrew()
    }

    fn open_camera(&self) -> io::Result<Box<dyn Camera>> {
        camera::open()
    }
}
