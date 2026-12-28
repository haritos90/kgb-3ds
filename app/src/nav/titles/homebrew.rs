//! Homebrew, FIRMs, DS and GBA games and releases, read together.

use std::sync::Arc;
use std::time::Instant;

use server::emu::prefs::Prefs;
use server::failure::Fault;
use server::firm::agb::{self, GbaMode};
use server::firm::{self, Firm};
use server::platform::Fs;
use server::roms::places::Places;
use server::roms::{self, Scanned};
use server::sources::{self, Sourced};
use server::state::{JobEnd, Kind, Note, Transfer};
use server::storage::RELEASES_FILE;
use server::store::homebrew::{Apps, misread};
use server::store::noted::NotedApps;
use server::store::sources::standing::Here;
use server::time;
use server::titles::homebrew::{self, HomebrewFile};
use server::titles::rows::Row;
use server::titles::table::KeptTable;

use super::{Built, State};
use crate::app::App;
use crate::nav::lane::Lane;
use crate::period::RETRY_PAUSE;
use crate::platform::Platform;

/// Reads kept to skip files that have not changed.
#[derive(Clone, Default)]
pub struct Cached {
    /// The `.3dsx` files read; the rows hold them once taken.
    pub files: Vec<HomebrewFile>,
    /// The running Luma3DS, then the payloads.
    pub firms: Vec<Firm>,
    /// Versions read from apps' files.
    pub sourced: Vec<Sourced>,
    /// All games found, and the shelves the limit cut.
    pub games: Scanned,
    pub table: KeptTable,
    /// Why the table on the card gave no app.
    pub misread: Option<Fault>,
    /// The table's apps that the Store's note proves.
    pub noted: Arc<NotedApps>,
    /// What starts GBA-mode titles, when Luma3DS's settings say.
    pub gba_mode: Option<GbaMode>,
    /// Per-system and per-game emulator launch preferences.
    pub emu_prefs: Prefs,
}

/// Whether `file` is the program the app runs from.
pub fn is_running(app: &App, file: &HomebrewFile) -> bool {
    app.plat.runs_as_homebrew() && homebrew::is_app(&file.path)
}

/// Reads the card as `job`; none when it was cancelled.
#[optimize(size)]
fn read(plat: &dyn Platform, sd: &dyn Fs, language: usize, known: &Cached, job: &Transfer) -> Option<Cached> {
    let files = homebrew::scan(sd, language, &known.files, job);
    // A table that read as empty is read again.
    let unread = KeptTable::default();
    let known_table = if known.table.releases.releases.is_empty() { &unread } else { &known.table };
    let table = KeptTable::read(sd, known_table, time::now(), job);
    let misread = misread(&table, sd).as_ref().map(Fault::of_io);
    let noted = Arc::new(NotedApps::read(sd, &table.releases.releases));
    let firms = firm::scan(sd, plat.luma(), &known.firms, job);
    let sourced = sources::scan(sd, &known.sourced, job);
    let games = roms::scan(sd, &Places::read(sd), &known.games, language, job);
    let gba_mode = agb::gba_mode(sd);
    let emu_prefs = server::wrap::sync::jobs::load_prefs(sd);
    if job.is_cancelled() {
        return None;
    }
    Some(Cached { files, firms, sourced, games, table, misread, noted, gba_mode, emu_prefs })
}

/// A card reading tagged with the patching stamp when started.
struct Reading {
    patching_stamp: u32,
    prefs_stamp: u32,
    /// The newest table it could see.
    table_turn: u32,
    cached: Cached,
}

/// Keeps a newer game-patching save over an older scan.
fn keep_game_patching(fresh: &mut [Firm], previous: &[Firm]) {
    let newer = previous.iter().find_map(|firm| match firm {
        Firm::Luma(luma) => Some(&luma.game_patching),
        Firm::File(_) => None,
    });
    let Some(newer) = newer else { return };
    for firm in fresh {
        if let Firm::Luma(luma) = firm {
            luma.game_patching = newer.clone();
        }
    }
}

#[derive(Default)]
pub struct Homebrew {
    /// The scan's result; none when it was cancelled.
    lane: Lane<Option<Reading>>,
    /// A reading the list has not taken yet.
    fresh: Option<Reading>,
    /// Readings taken, so the list is built again after each.
    readings: u32,
    /// The start scan is over, read or cancelled.
    has_ended: bool,
    /// Moves whenever game patching saves a newer value.
    patching_stamp: u32,
    /// Moves whenever Launch as saves newer prefs.
    prefs_stamp: u32,
    /// The card may have changed since the last reading.
    is_stale: bool,
    /// Moves with each new table on the card.
    table_turn: u32,
    /// The newest table that the list was built from.
    listed_table: u32,
    /// The earliest the next reading starts.
    pause: Option<Instant>,
    /// The newest reading asked for that a started one covers.
    served: u64,
}

impl Homebrew {
    /// Notes a newer game-patching save; older scans keep it.
    pub fn note_patching_saved(&mut self) {
        self.patching_stamp = self.patching_stamp.wrapping_add(1);
    }

    /// Notes newer Launch as prefs; older scans keep them.
    pub fn note_prefs_saved(&mut self) {
        self.prefs_stamp = self.prefs_stamp.wrapping_add(1);
    }

    /// Replaces `cached` with the latest reading; returns its files.
    pub fn take_into(&mut self, cached: &mut Cached) -> Option<Vec<HomebrewFile>> {
        let mut found = self.fresh.take()?;
        if found.patching_stamp != self.patching_stamp {
            keep_game_patching(&mut found.cached.firms, &cached.firms);
        }
        if found.prefs_stamp != self.prefs_stamp {
            found.cached.emu_prefs = cached.emu_prefs.clone();
        }
        self.listed_table = found.table_turn;
        *cached = found.cached;
        Some(std::mem::take(&mut cached.files))
    }

    /// A reading that waits for the titles.
    fn latest(&self) -> Option<&Cached> {
        self.fresh.as_ref().map(|reading| &reading.cached)
    }

    pub fn readings(&self) -> u32 {
        self.readings
    }

    pub fn has_ended(&self) -> bool {
        self.has_ended
    }

    /// Reads again what a cancelled start scan left unread.
    pub fn read_unread(&mut self) {
        self.is_stale |= self.has_ended && self.readings == 0;
    }

    /// Reads the files and the list again.
    pub fn reload(&mut self) {
        self.is_stale = true;
    }

    /// Whether finished work waits for a reading not yet started.
    fn is_asked(&self, app: &App) -> bool {
        app.state.card_read_asked().is_some_and(|asked| asked > self.served)
    }

    /// Takes a finished reading; starts one, reusing `known` reads.
    pub fn prepare(&mut self, app: &App, known: impl FnOnce() -> Cached) {
        if let Some(reading) = self.lane.take() {
            self.has_ended = true;
            // A cancelled reading keeps the old list and starts none.
            if reading.is_some() {
                self.fresh = reading;
                self.readings = self.readings.wrapping_add(1);
            }
        }
        let is_wanted = !self.has_ended || self.is_stale || self.is_asked(app);
        let is_paused = self.pause.is_some_and(|until| Instant::now() < until);
        if !is_wanted || is_paused || !self.lane.is_free() {
            return;
        }
        let (plat, sd, language, known) = (app.plat.clone(), app.sd.clone(), app.plat.icon_language(), known());
        let (state, opener, asked) = (app.state.clone(), app.store_opener(), app.state.card_read_asked());
        // The first reading is the scan's; later ones, their change's.
        let scan = (self.readings == 0).then(|| state.scan_pass());
        let job = scan.as_ref().map_or_else(|| state.unlisted(Kind::TitleScan.into()), |scan| scan.transfer.clone());
        let (patching_stamp, prefs_stamp, table_turn) = (self.patching_stamp, self.prefs_stamp, self.table_turn);
        let reading = move || {
            let found = read(plat.as_ref(), sd.as_ref(), language, &known, &job);
            if let Some(scan) = scan {
                scan.end(if found.is_some() { JobEnd::Done } else { JobEnd::Cancelled });
            }
            asked.inspect(|asked| state.card_read_done(*asked));
            if let Some(found) = &found {
                found.table.programs.log(&state, known.table.programs);
                // The next reading takes what is completed now.
                if found.noted.is_partial() {
                    opener.complete_note();
                }
            }
            if let Some(why) = found.as_ref().and_then(|found| found.misread.as_ref())
                && known.misread.is_none()
            {
                state.log(Note::view_failed(RELEASES_FILE, why.clone()));
            }
            found.map(|cached| Reading { patching_stamp, prefs_stamp, table_turn, cached })
        };
        // A job that never starts takes its scan along.
        let is_started = self.lane.start(app, reading);
        if is_started {
            self.served = asked.unwrap_or(self.served);
        }
        self.is_stale &= !is_started;
        self.pause = (!is_started).then(|| Instant::now() + RETRY_PAUSE);
    }
}

impl State {
    /// Reads the files again for a new table.
    pub fn reload_table(&mut self) {
        self.homebrew.table_turn = self.homebrew.table_turn.wrapping_add(1);
        self.homebrew.reload();
    }

    /// Whether the kept table matches the latest scan without errors.
    pub fn is_table_ready(&self) -> bool {
        self.homebrew.listed_table == self.homebrew.table_turn && !self.has_misread()
    }

    /// Whether NAND titles have not been read yet.
    pub fn is_nand_unread(&self) -> bool {
        self.is_nand_unread
    }

    /// Outdated homebrew, once counted against the newest readable table.
    pub fn outdated_homebrew(&self) -> Option<usize> {
        self.outdated.filter(|_| self.is_table_ready())
    }

    /// Outdated SD apps when NAND titles are unread.
    pub fn outdated_sd_apps(&self) -> Vec<crate::nav::store::OutdatedApp> {
        let mut seen: Vec<usize> = Vec::new();
        let mut found: Vec<crate::nav::store::OutdatedApp> = Vec::new();
        for row in &self.every {
            let (news, version) = match row {
                Row::Title { family, news } => (
                    news,
                    server::titles::title_type::told_version(family, self.release(news)).map(|ver| ver.to_string()),
                ),
                Row::File { news, .. } => (news, None),
                Row::Firm { firm, news } => (news, firm.version().map(|ver| ver.to_string())),
                Row::Rom { .. } | Row::Section { .. } => continue,
            };
            let Some(index) = news.release.filter(|_| news.standing == server::homebrew::standing::Standing::Outdated)
            else {
                continue;
            };
            let Some(release) = self.cached.table.releases.releases.get(index) else { continue };
            if seen.contains(&index) {
                continue;
            }
            seen.push(index);
            let installed = self.recorded(row).version.map(super::release::in_full).or(version).unwrap_or_default();
            let latest = super::release::latest(release).unwrap_or_default();
            found.push(crate::nav::store::OutdatedApp { name: release.name.clone(), installed, latest });
        }
        found.sort_by_key(|app| app.name.to_ascii_lowercase());
        found
    }

    /// The kept table's apps; unmarked until titles are listed.
    pub fn apps(&self) -> Option<&Arc<Apps>> {
        self.apps.as_ref()
    }

    /// What finds added stores' apps, once titles are listed.
    pub fn here(&self) -> Option<&Arc<Here>> {
        self.here.as_ref()
    }

    /// Whether the table on the card gave no app.
    pub fn has_misread(&self) -> bool {
        self.homebrew.latest().unwrap_or(&self.cached).misread.is_some()
    }

    /// Shows the table's apps unmarked until all titles are listed.
    pub(super) fn follow_unlisted(&mut self, app: &App) {
        // The SD card's titles alone take the reading too.
        let taken = (self.homebrew.readings() > 0).then_some(&self.cached);
        let latest = self.homebrew.latest().or(taken).filter(|_| !app.plat.has_titles());
        let Some(Cached { table, .. }) = latest else { return };
        let releases = &table.releases;
        if self.apps.as_ref().is_none_or(|apps| apps.is_unmarked() && !apps.is_of(releases)) {
            self.apps = Some(Arc::new(Apps::unmarked(releases)));
        }
    }

    /// Lists and reads titles once nothing installs; retries paced.
    pub(super) fn keep_listed(&mut self, app: &App) {
        if !app.plat.wants_titles_read() {
            self.list_pause = None;
            return;
        }
        let is_due = self.list_pause.is_none_or(|until| Instant::now() >= until);
        if is_due && !app.state.is_installing() {
            app.plat.clone().load_titles(&app.state, &app.storages);
            self.list_pause = Some(Instant::now() + RETRY_PAUSE);
        }
    }

    /// Follows the apps among `listed`, every row before a search.
    pub(super) fn follow_apps(&mut self, listed: &[Row], key: &Built) {
        let made_of = |built: &Built| (built.stamp, built.turn, built.homebrew, built.has_added);
        let is_same = self.built.as_ref().is_some_and(|built| made_of(built) == made_of(key));
        if key.homebrew == 0 || (is_same && self.apps.is_some()) {
            return;
        }
        let table = &self.cached.table;
        let apps = Apps::noted(table, &self.cached.noted, listed);
        // The same apps stay, so what follows them rests.
        if self.apps.as_deref() != Some(&apps) {
            self.apps = Some(Arc::new(apps));
        }
        let here = key.has_added.then(|| Here::of(listed, &self.cached.noted));
        if self.here.as_deref() != here.as_ref() {
            self.here = here.map(Arc::new);
        }
    }
}
