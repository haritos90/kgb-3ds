//! Reads waiting titles one by one: names, then the rest.

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lang::Label;

use super::Dates;
use super::forwarder::{self, Nand, Probe};
use super::home_icons::HomeIcons;
use super::listing::{Details, Found, Listed, Listing, Task, TitleSource};
use crate::failure::{Failure, Fault};
use crate::games::Facts;
use crate::platform::{Fs, Media, Probed, Stage, Title};
use crate::state::{JobEnd, Note, State, Transfer};
use crate::storage::container::Unread;
use crate::title_id;

/// One stage's readings: how many and how long.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub count: u32,
    pub spent: Duration,
}

impl Tally {
    fn add(&mut self, began: Instant) {
        self.count += 1;
        self.spent += began.elapsed();
    }
}

/// What one reader's run read.
#[derive(Debug, Default)]
pub struct Run {
    pub named: Tally,
    pub detailed: Tally,
    /// Forwarder reads, a part of `detailed`.
    pub probed: Tally,
    /// Titles whose game path was refused, and why.
    pub ignored: Vec<(u64, Failure)>,
    /// Icon files that would not open.
    pub unnamed: u32,
    /// The first of their causes.
    pub failure: Option<io::Error>,
    /// Readings dropped: their row changed meanwhile.
    pub dropped: u32,
    /// Why the readings were not kept.
    pub unkept: Option<io::Error>,
}

/// Counts a title read whole: dated, or NAND without date.
fn count_date(job: &Transfer, installed: Option<u64>, media: Option<Media>) {
    match (installed, media) {
        (Some(_), _) => job.found_one(),
        (None, Some(Media::Nand)) => job.skipped_one(),
        (None, _) => {}
    }
}

/// Counts the dates of titles listed from kept readings.
fn titles_whole(job: &Transfer) -> impl Fn(&Title) + '_ {
    move |title| count_date(job, title.installed, title.media)
}

/// What one run reads with: dates and the TWL NAND.
struct Means<'a> {
    dates: Option<Dates<'a>>,
    nand: Nand,
}

fn millis_u64(spent: Duration) -> u64 {
    u64::try_from(spent.as_millis()).unwrap_or(u64::MAX)
}

impl Run {
    /// What a forwarder's or icon's files name; none for others.
    fn starts(
        &mut self,
        source: &dyn TitleSource,
        nand: &Nand,
        facts: &Facts,
        task: &Task,
        details: &Details,
    ) -> Option<Probed> {
        let probe = Probe::of(&task.build, &details.product, facts)?;
        let began = Instant::now();
        let read = forwarder::read(source, nand, &task.build, probe);
        self.probed.add(began);
        read.inspect_err(|failure| self.ignored.push((task.build.id, *failure))).ok().flatten()
    }

    /// Reads `task` into its row; what it found, unless dropped.
    #[inline(never)]
    #[optimize(size)]
    fn take(
        &mut self,
        listing: &Listing,
        source: &dyn TitleSource,
        means: &Means,
        facts: &Facts,
        task: &Task,
    ) -> Option<Found> {
        let began = Instant::now();
        let found = if task.stage == Stage::Named {
            let named = match source.named(&task.build) {
                Ok(named) => Some(named),
                Err(error) => {
                    self.unnamed += 1;
                    self.failure.get_or_insert(error);
                    None
                }
            };
            self.named.add(began);
            Found::Named(named)
        } else {
            let details = source.details(&task.build);
            let listed = Title { id: task.build.id, media: Some(task.build.media), ..Title::default() };
            let installed = means.dates.as_ref().and_then(|dates| dates.of(&listed));
            let starts = self.starts(source, &means.nand, facts, task, &details);
            self.detailed.add(began);
            Found::Details { details, installed, starts }
        };
        let is_taken = listing.take(task, found.clone());
        self.dropped += u32::from(!is_taken);
        is_taken.then_some(found)
    }

    /// The debug line's figures; none when nothing was read.
    pub fn stats(&self, spent: Duration) -> Option<String> {
        let read = self.named.count + self.detailed.count > 0;
        read.then(|| {
            let (named, detailed) = (self.named, self.detailed);
            format!(
                "named={} named_ms={} detailed={} detailed_ms={} probed={} probed_ms={} dropped={} ms={}",
                named.count,
                millis_u64(named.spent),
                detailed.count,
                millis_u64(detailed.spent),
                self.probed.count,
                millis_u64(self.probed.spent),
                self.dropped,
                millis_u64(spent)
            )
        })
    }
}

impl Listed {
    /// The debug line's figures.
    pub fn stats(&self, spent: Duration) -> String {
        format!("listed={} kept={} ms={}", self.titles, self.kept, millis_u64(spent))
    }
}

/// Reads every waiting title until none waits or `job` stops.
pub fn read_all(listing: &Listing, source: &dyn TitleSource, fs: Option<&dyn Fs>, job: Option<&Transfer>) -> Run {
    read_then(listing, source, fs, job, false).0
}

/// As `read_all`; reads HOME icons when `reads_home`.
#[optimize(size)]
fn read_then(
    listing: &Listing,
    source: &dyn TitleSource,
    fs: Option<&dyn Fs>,
    job: Option<&Transfer>,
    reads_home: bool,
) -> (Run, Option<String>) {
    let means = Means { dates: fs.map(Dates::new), nand: Nand::default() };
    let (mut run, mut home) = (Run::default(), None);
    let is_stopped = || job.is_some_and(Transfer::is_cancelled);
    // This run's reads and count; the card adds its own.
    let (mut read, mut counted) = (0, 0);
    let mut count = |read: u64| {
        let wanted = read + listing.waiting() as u64;
        job.inspect(|job| job.add_total(wanted.saturating_sub(counted)));
        counted = counted.max(wanted);
    };
    loop {
        listing.check_facts(fs);
        let facts = listing.facts();
        count(read);
        while !is_stopped()
            && let Some(task) = listing.next()
        {
            let found = run.take(listing, source, &means, &facts, &task);
            if let (Some(job), Some(Found::Details { installed, .. })) = (job, found) {
                job.add_done(1);
                read += 1;
                count_date(job, installed, Some(task.build.media));
            }
            count(read);
        }
        listing.check_games(fs);
        run.unkept = fs.and_then(|fs| listing.keep(fs).err());
        if is_stopped() {
            listing.pause();
            return (run, home);
        }
        if reads_home {
            home = read_home(listing, source);
        }
        if listing.finish() {
            return (run, home);
        }
    }
}

/// Notes HOME Menu's DS-type apps, if any; the debug line.
fn read_home(listing: &Listing, source: &dyn TitleSource) -> Option<String> {
    listing.has_ds_apps().then(|| {
        let nand = source.ctr_nand().map_err(Unread::Closed);
        let read = nand.and_then(|nand| HomeIcons::read(nand.as_ref(), source.region()));
        listing.set_home(|title| read.as_ref().ok().map(|icons| icons.has(title)));
        read.map_or_else(
            |unread| format!("home_icons=unknown:{unread}"),
            |icons| format!("home_icons={}", icons.count()),
        )
    })
}

/// Gives the reader's place back when its run panics.
struct Unwinding<'a>(&'a Listing);

impl Drop for Unwinding<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.release();
        }
    }
}

/// One reader's run: lists when unlisted, then reads what waits.
pub fn scan(listing: &Listing, source: &dyn TitleSource, state: &Arc<State>, fs: Option<&dyn Fs>, is_debug: bool) {
    let _unwinding = Unwinding(listing);
    let began = Instant::now();
    // A changed title is read as part of its change.
    let job = listing.is_new_list().then(|| state.scan_pass());
    let transfer = job.as_ref().map(|job| job.transfer.as_ref());
    let tell = |error: &io::Error| {
        if listing.is_new_list_failure(true) {
            state.log(Note::service_unavailable(Label::ServiceTitleList, error));
        }
    };
    listing.take_unread().iter().for_each(tell);
    let unlisted = match listing.list(source, fs) {
        Ok(listed) => {
            listing.is_new_list_failure(false);
            if let Some(listed) = listed {
                if let Some(transfer) = transfer {
                    transfer.add_total(listed.kept as u64);
                    transfer.add_done(listed.kept as u64);
                    let whole = titles_whole(transfer);
                    listing.with(|titles| titles.iter().filter(|title| !title.is_reading()).for_each(whole));
                }
                if is_debug {
                    state.log(Note::title_scan_stats(&listed.stats(began.elapsed())));
                }
            }
            None
        }
        Err(error) => {
            tell(&error);
            let fault = Fault::of_io(&error);
            // The SD card's titles are read even so.
            if listing.finish() {
                if let Some(job) = job {
                    job.end(JobEnd::Failed(fault));
                }
                return;
            }
            Some(fault)
        }
    };
    let (run, home) = read_then(listing, source, fs, transfer, is_debug);
    if let Some(told) = home {
        state.log(Note::title_scan_stats(&told));
    }
    let is_unnamed = listing.with(|titles| !titles.is_empty() && titles.iter().all(|title| title.name.is_empty()));
    if let Some(cause) = run.failure.as_ref().filter(|_| run.unnamed == run.named.count && is_unnamed == Some(true)) {
        state.log(Note::title_names_unavailable(cause));
    }
    if listing.is_new_keep_failure(run.unkept.is_some())
        && let Some(cause) = &run.unkept
    {
        state.log(Note::title_list_not_kept(cause));
    }
    for (id, failure) in &run.ignored {
        state.log(Note::forwarder_path_ignored(&title_id::hex(*id).to_string(), *failure));
    }
    if let Some(stats) = run.stats(began.elapsed()).filter(|_| is_debug) {
        state.log(Note::title_scan_stats(&stats));
    }
    if let Some(job) = job {
        let is_cancelled = job.transfer.is_cancelled();
        job.end(if is_cancelled { JobEnd::Cancelled } else { unlisted.map_or(JobEnd::Done, JobEnd::Failed) });
    }
}

#[cfg(test)]
mod tests;
