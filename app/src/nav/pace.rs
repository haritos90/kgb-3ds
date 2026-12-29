//! What the screens show that changes without a press.

use std::hash::Hash;
use std::time::Instant;

use server::time;
use ui::model::Tab;
use ui::pace::{Frames, Pace, Stamp};

use super::{Ask, Nav, Signals, home, store};
use crate::app::App;
use crate::period::RETRY_PAUSE;
use crate::platform::UpdateStage;
use crate::view::View;

const SECS_PER_MINUTE: u64 = 60;

/// What the player shows that a command may change.
fn music(app: &App) -> impl Hash {
    let view = app.music.view();
    (
        view.status,
        view.now,
        view.elapsed,
        view.place,
        view.shuffle,
        view.repeat,
        view.volume,
        app.music.refusal().is_some(),
    )
}

/// Schedules a retry once work found no thread.
pub fn retry_refused(signals: &Signals, frames: &mut Frames) {
    if signals.take_refused() {
        frames.retry_at(Instant::now() + RETRY_PAUSE);
    }
}

impl Nav {
    /// How this pass's screens may change on their own.
    #[optimize(speed)]
    pub fn pace(&self, app: &App, view: &View) -> Pace {
        if let Some(pace) = self.scan.pace() {
            return pace;
        }
        let until = match self.tab {
            Tab::Titles => self.titles.until(),
            Tab::Files => self.files.until(),
            Tab::Music => self.music.until(),
            Tab::System => self.system.until(),
            Tab::Homebrew | Tab::Store => self.store.until(),
            Tab::Home => self.home.until(),
        };
        if self.is_moving(app) {
            return if self.tab == Tab::Home
                && let Some(until) = until
            {
                Pace::Stepping(until)
            } else {
                Pace::Moving
            };
        }
        let shown = self.shown(app, view);
        let stamp = match self.tab {
            Tab::Home => home::stamp(app, shown),
            Tab::System => self.system.stamp(app, shown, self.store.homebrew_updates(&self.titles)),
            Tab::Music => self.music.stamp(shown),
            Tab::Homebrew | Tab::Store => store::stamp(app, shown),
            Tab::Titles | Tab::Files => shown,
        };
        Pace::Still { stamp, until }
    }

    /// What every tab shows or follows: clock, status, log, lists.
    fn shown(&self, app: &App, view: &View) -> Stamp {
        let settings = app.state.settings();
        let format = settings.time;
        let wall = time::now();
        let clock = if format == format.with_seconds() { wall } else { wall / SECS_PER_MINUTE };
        let marks = self.drawn(&settings).has_status_marks.then(|| {
            if self.meter.is_stale(Instant::now()) {
                ui::model::StatusMarks::default()
            } else {
                self.meter.status_marks()
            }
        });
        // Nothing comes after the end: only the newest number.
        let log = app.state.with_log_since(u64::MAX, |fresh| fresh.seq);
        let stamp = self.setup.stamp(Stamp::default());
        stamp
            .with(self.tab() as u64)
            .with(clock)
            .with(log)
            .with(u64::from(app.state.settings_stamp()))
            .with(u64::from(app.state.finished_stamp()))
            .with(u64::from(view.status.stamp()))
            .with(u64::from(self.news))
            .with(u64::from(self.ask_stamp))
            .with(u64::from(app.refusals.stamp()))
            .with_hashed(&self.qr.as_ref().map(|code| (code.address(), code.seconds())))
            .with_hashed(&marks)
            .with_flag(app.should_serve)
            .with_flag(app.restart_waits())
            .with_flag(app.state.screens() == Some(true))
            .with(u64::from(app.plat.titles_stamp()))
            .with(u64::from(app.plat.card_stamp()))
            .with(u64::from(app.emu_prefs.stamp()))
            .with_hashed(&music(app))
    }

    /// Whether a prompt, button test or update holds screens lit.
    pub fn holds_screens(&self, app: &App) -> bool {
        // What a due leave waits for may wait all night.
        (self.ask.is_some() && !self.is_ask_raised() && !self.asks_about_text())
            || self.system.is_testing()
            || self.update_stage(app) != UpdateStage::Idle
            || self.plan.counting().is_some()
    }

    /// Whether something on screen changes from frame to frame.
    fn is_moving(&self, app: &App) -> bool {
        let is_lit = app.state.screens() == Some(true);
        // Job arrows, song note and plaque marquee move while lit.
        (is_lit && (app.music.view().keeps_awake() || self.has_mini_marquee(app)))
            || self.update_stage(app) != UpdateStage::Idle
            || self.plan.counting().is_some()
            || (matches!(&self.ask, Some(Ask::Install { counts, .. }) if counts.waits_for_titles())
                && app.plat.has_titles())
            || app.state.transfer_count() > 0
            || (matches!(self.tab, Tab::Titles | Tab::Files | Tab::Homebrew | Tab::Store) && self.titles.is_behind(app))
            || (self.tab == Tab::Files && self.files.is_moving())
            || (self.tab == Tab::Music && self.music.is_moving())
            || (self.tab == Tab::System && self.system.is_moving(app))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use server::platform::Media;
    use ui::model::{FactRow, Key, Tab, Top, TopScreen};
    use ui::pace::Frames;

    use super::retry_refused;
    use crate::language;
    use crate::nav::tests::on;
    use crate::period::{FRAME, RETRY_PAUSE};
    use crate::tests::wait_until;

    const SYSTEM_TITLE: u64 = 0x0004_0010_0002_1000;

    fn is_short_name_pending(top: &TopScreen) -> bool {
        let Top::Properties(page) = &top.body else { panic!("not Properties") };
        let short_name = language::text(ui::Label::FactShortName);
        page.rows.rows.iter().any(|row| {
            matches!(row, FactRow::Fact { label, value, .. } if label == short_name && value == language::PENDING)
        })
    }

    #[test]
    fn a_refused_retry_waits_for_the_worker_pause_to_expire() {
        let mut bench = on("retry-refused-properties", Tab::Titles);
        bench.list_titles([SYSTEM_TITLE], Media::Nand);
        let _ = bench.screens();
        bench.press(Key::X);
        bench.fake.is_full.store(true, Ordering::Relaxed);
        // The worker's pause starts well after its frame.
        let frame_start = Instant::now().checked_sub(Duration::from_millis(80)).unwrap();
        let mut frames = Frames::new(FRAME, frame_start);
        let pace = bench.nav.pace(&bench.app, &bench.view);
        assert!(frames.is_due(pace, true, frame_start));
        let (before, _) = bench.screens();
        assert!(is_short_name_pending(&before), "Properties starts pending");
        retry_refused(bench.app.signals, &mut frames);
        bench.fake.is_full.store(false, Ordering::Relaxed);
        // Just past pre-draw plus pause must not fire early.
        let early = frame_start + RETRY_PAUSE + Duration::from_millis(5);
        let pace = bench.nav.pace(&bench.app, &bench.view);
        assert!(!frames.is_due(pace, false, early), "retry fired before worker pause ended");
        let mut is_shown = || {
            let pace = bench.nav.pace(&bench.app, &bench.view);
            frames.is_due(pace, false, Instant::now()) && {
                let _ = bench.screens();
                !is_short_name_pending(&bench.screens().0)
            }
        };
        wait_until(&mut is_shown, "Properties stayed pending after worker pause expired");
    }

    #[test]
    fn switching_screens_dark_changes_the_still_stamp() {
        let bench = on("pace-dark-stamp", Tab::Home);
        let lit = bench.nav.pace(&bench.app, &bench.view);
        bench.app.state.show_screens(false);
        let dark = bench.nav.pace(&bench.app, &bench.view);
        assert_ne!(lit, dark);
    }
}
