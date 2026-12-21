use std::time::{Duration, Instant};

use server::config::Settings;
use server::failure::Failure;
use server::state::{Active, FinishedInstall, Job, JobEnd, Kind, Reach, Subject, Versions, Weight};

use super::*;
use crate::tests::{Bench, answered};

/// Frames between two readings of the loop.
const FRAME: Duration = Duration::from_millis(100);
/// Longest event sequence tried, over every kind of event.
const SEQUENCE: u32 = 5;

/// How a job may end.
#[derive(Clone, Copy, Debug)]
enum Event {
    Frame,
    Press,
    Start,
    EndWell,
    EndBadly,
    EndCancelled,
    SettingOff,
    SettingOn,
    Wait,
}

const EVENTS: [Event; 9] = [
    Event::Frame,
    Event::Press,
    Event::Start,
    Event::EndWell,
    Event::EndBadly,
    Event::EndCancelled,
    Event::SettingOff,
    Event::SettingOn,
    Event::Wait,
];

/// A bench with the LED setting on, and a beacon.
struct Stage {
    bench: Bench,
    beacon: Beacon,
    now: Instant,
    running: Vec<Active>,
}

impl Stage {
    fn new(name: &str) -> Stage {
        let settings = Settings { has_job_led: true, ..answered() };
        let bench = Bench::new(name, Some(&settings));
        Stage { bench, beacon: Beacon::default(), now: Instant::now(), running: Vec::new() }
    }

    /// Turns the LED setting on or off, unsaved.
    fn switch(&self, is_on: bool) {
        self.bench.app.state.edit_settings(|settings| settings.has_job_led = is_on);
    }

    /// One frame, `by` later.
    fn pass(&mut self, by: Duration, is_pressed: bool) {
        self.now += by;
        self.beacon.follow(&self.bench.app, is_pressed, self.now);
    }

    fn frame(&mut self) {
        self.pass(FRAME, false);
    }

    /// A frame once the settling time has passed.
    fn settle(&mut self) {
        self.pass(LED_SETTLE + FRAME, false);
    }

    /// Starts a job of `kind`.
    fn start(&mut self, kind: Kind) {
        let job = Job::new(kind, Subject::Name("a.cia".into()));
        self.running.push(self.bench.app.state.begin(job, 1, Reach::Anywhere));
    }

    /// Starts an install that a device sent.
    fn start_install_from_device(&mut self) {
        let device = Some("192.168.1.20".parse().unwrap());
        self.running.push(self.bench.app.state.begin_install(device, "a.cia", 1, Versions::default()));
    }

    /// Ends the oldest job, an install, as the installer does.
    fn finish_install_from_device(&mut self) {
        self.bench.app.state.finish_install(FinishedInstall::new("a.cia", 1, Duration::ZERO, None));
        self.running.remove(0);
    }

    /// Ends the oldest running job, if any.
    fn end(&mut self, end: JobEnd) {
        if !self.running.is_empty() {
            self.running.remove(0).end(end);
        }
    }

    /// Ends the oldest running job of `kind`.
    fn end_kind(&mut self, kind: Kind, end: JobEnd) {
        if let Some(at) = self.running.iter().position(|active| active.transfer.job().kind == kind) {
            self.running.remove(at).end(end);
        }
    }

    fn fail() -> JobEnd {
        JobEnd::Failed(Failure::ConnectionClosed.into())
    }

    /// Every pattern the LED was told, in order.
    fn told(&self) -> Vec<Pattern> {
        self.bench.fake.led.lock().unwrap().clone()
    }

    /// Whether the LED is dark: never lit, or told off.
    fn is_dark(&self) -> bool {
        self.told().last().is_none_or(|pattern| *pattern == Pattern::OFF)
    }

    fn glows(&self) -> Vec<Pattern> {
        self.told().into_iter().filter(|pattern| *pattern != Pattern::OFF).collect()
    }

    /// Lines of the log that name the LED.
    fn logged(&self) -> usize {
        let locale = ui::Language::DEFAULT.locale();
        self.bench.app.state.with_log_since(0, |fresh| {
            fresh.lines.map(|line| line.text(locale)).filter(|text| text.contains("notification LED")).count()
        })
    }

    /// A job ended well and the spell settled.
    fn spell(&mut self, end: JobEnd) {
        self.start(Kind::Install);
        self.frame();
        self.end(end);
        self.frame();
        self.settle();
    }

    fn apply(&mut self, event: Event) {
        let mut is_pressed = false;
        match event {
            Event::Frame => {}
            Event::Press => is_pressed = true,
            Event::Start => self.start(Kind::Install),
            Event::EndWell => self.end(JobEnd::Done),
            Event::EndBadly => self.end(Stage::fail()),
            Event::EndCancelled => self.end(JobEnd::Cancelled),
            Event::SettingOff => self.switch(false),
            Event::SettingOn => self.switch(true),
            Event::Wait => return self.settle(),
        }
        self.pass(FRAME, is_pressed);
    }

    /// Ends every job left, as a quiet cancel.
    fn clear(&mut self) {
        while !self.running.is_empty() {
            self.end(JobEnd::Cancelled);
        }
        self.bench.fake.led.lock().unwrap().clear();
        self.switch(true);
        self.beacon = Beacon::default();
    }
}

#[test]
fn nothing_lights_while_the_setting_is_off() {
    let mut stage = Stage::new("led-off");
    stage.switch(false);
    stage.spell(JobEnd::Done);
    stage.spell(Stage::fail());
    assert!(stage.told().is_empty());
}

#[test]
fn the_last_job_ending_well_blinks_green_once_the_spell_settles() {
    let mut stage = Stage::new("led-done");
    stage.start(Kind::Install);
    stage.frame();
    stage.end(JobEnd::Done);
    stage.frame();
    assert!(stage.told().is_empty(), "it waits in case another job follows");
    stage.settle();
    assert_eq!(stage.told(), [Pattern::of(Glow::Done)]);
    // Left alone, it asks nothing more.
    (0..20).for_each(|_| stage.frame());
    assert_eq!(stage.told().len(), 1);
}

#[test]
fn a_failure_anywhere_in_the_spell_makes_the_blinks_amber() {
    let mut stage = Stage::new("led-failed");
    stage.start(Kind::Install);
    stage.start(Kind::Upload);
    stage.frame();
    stage.end(JobEnd::Done);
    stage.frame();
    stage.end(Stage::fail());
    stage.frame();
    stage.settle();
    assert_eq!(stage.told(), [Pattern::of(Glow::Failed)]);
}

#[test]
fn a_spell_of_cancels_alone_lights_nothing() {
    let mut stage = Stage::new("led-cancelled");
    stage.spell(JobEnd::Cancelled);
    assert!(stage.told().is_empty());
}

#[test]
fn scans_and_checks_light_nothing() {
    let mut stage = Stage::new("led-scans");
    for kind in [Kind::TitleScan, Kind::Check] {
        stage.start(kind);
        stage.frame();
        stage.end(JobEnd::Done);
        stage.frame();
        stage.settle();
    }
    assert!(stage.told().is_empty());
}

#[test]
fn every_kind_lights_the_led_by_its_weight() {
    let mut stage = Stage::new("led-kinds");
    for kind in Kind::ALL {
        for (end, glow) in
            [(JobEnd::Done, Some(Glow::Done)), (Stage::fail(), Some(Glow::Failed)), (JobEnd::Cancelled, None)]
        {
            stage.clear();
            stage.start(kind);
            stage.frame();
            assert_eq!(stage.bench.app.state.work_count(), usize::from(kind.weight() == Weight::Major), "{kind:?}");
            stage.end(end.clone());
            stage.frame();
            stage.settle();
            let expected: Vec<Pattern> =
                glow.filter(|_| kind.weight() == Weight::Major).map(Pattern::of).into_iter().collect();
            assert_eq!(stage.told(), expected, "{kind:?} ending {end:?}");
        }
    }
}

#[test]
fn a_failing_update_check_lights_nothing() {
    let mut stage = Stage::new("led-check-fails");
    stage.start(Kind::Check);
    stage.frame();
    stage.end(Stage::fail());
    stage.frame();
    stage.settle();
    assert!(stage.told().is_empty());
}

#[test]
fn an_install_sent_by_a_link_lights_the_led() {
    let mut stage = Stage::new("led-link");
    stage.start_install_from_device();
    stage.frame();
    stage.finish_install_from_device();
    stage.frame();
    stage.settle();
    assert_eq!(stage.told(), [Pattern::of(Glow::Done)]);
}

#[test]
fn a_minor_job_starting_leaves_a_lit_led_lit_and_a_major_one_puts_it_out() {
    let mut stage = Stage::new("led-weights");
    stage.spell(JobEnd::Done);
    assert!(!stage.is_dark());
    for kind in [Kind::Check, Kind::Download, Kind::Measure, Kind::TitleScan] {
        stage.start(kind);
        stage.frame();
        assert!(!stage.is_dark(), "{kind:?} put it out");
    }
    stage.settle();
    assert_eq!(stage.glows().len(), 1, "minor jobs light nothing more");
    stage.start(Kind::Upload);
    stage.frame();
    assert!(stage.is_dark());
}

#[test]
fn a_batch_of_a_major_and_a_minor_job_reports_the_major_ending() {
    let mut stage = Stage::new("led-mixed");
    // The minor job fails, the major one goes well.
    stage.start(Kind::Install);
    stage.start(Kind::Download);
    stage.frame();
    stage.end_kind(Kind::Download, Stage::fail());
    stage.frame();
    stage.end_kind(Kind::Install, JobEnd::Done);
    stage.frame();
    stage.settle();
    assert_eq!(stage.told(), [Pattern::of(Glow::Done)]);
    // The other way round.
    stage.clear();
    stage.start(Kind::Install);
    stage.start(Kind::Download);
    stage.frame();
    stage.end_kind(Kind::Install, Stage::fail());
    stage.frame();
    stage.end_kind(Kind::Download, JobEnd::Done);
    stage.frame();
    stage.settle();
    assert_eq!(stage.told(), [Pattern::of(Glow::Failed)]);
}

#[test]
fn a_press_or_touch_puts_a_lit_led_out() {
    let mut stage = Stage::new("led-press");
    stage.spell(JobEnd::Done);
    assert_eq!(stage.glows().len(), 1);
    assert!(!stage.is_dark());
    stage.pass(FRAME, true);
    assert!(stage.is_dark());
    assert_eq!(stage.told().len(), 2);
    stage.pass(FRAME, true);
    assert_eq!(stage.told().len(), 2, "a dark LED is not told again");
}

#[test]
fn a_press_during_the_settle_means_the_end_was_seen() {
    let mut stage = Stage::new("led-seen");
    stage.start(Kind::Install);
    stage.frame();
    stage.end(JobEnd::Done);
    stage.frame();
    stage.pass(FRAME, true);
    stage.settle();
    assert!(stage.told().is_empty());
}

#[test]
fn a_new_job_puts_a_lit_led_out() {
    let mut stage = Stage::new("led-new-job");
    stage.spell(JobEnd::Done);
    assert!(!stage.is_dark());
    stage.start(Kind::Upload);
    stage.frame();
    assert!(stage.is_dark());
    // Its own end lights it again.
    stage.end(JobEnd::Done);
    stage.frame();
    stage.settle();
    assert_eq!(stage.glows().len(), 2);
    assert!(!stage.is_dark());
}

#[test]
fn a_batch_blinks_once_at_its_end() {
    let mut stage = Stage::new("led-batch");
    for _ in 0..3 {
        stage.start(Kind::Install);
        stage.frame();
        stage.end(JobEnd::Done);
        // The next starts within the settling time.
        stage.pass(LED_SETTLE / 2, false);
    }
    assert!(stage.told().is_empty());
    stage.settle();
    assert_eq!(stage.told(), [Pattern::of(Glow::Done)]);
}

#[test]
fn turning_the_setting_off_puts_a_lit_led_out() {
    let mut stage = Stage::new("led-switched");
    stage.spell(JobEnd::Done);
    stage.switch(false);
    stage.frame();
    assert!(stage.is_dark());
    stage.spell(JobEnd::Done);
    assert_eq!(stage.glows().len(), 1, "off lights nothing again");
}

#[test]
fn stopping_puts_a_lit_led_out_and_lights_nothing_after() {
    let mut stage = Stage::new("led-stop");
    stage.spell(JobEnd::Done);
    stage.beacon.stop(&stage.bench.app);
    assert!(stage.is_dark());
    let sent = stage.told().len();
    stage.beacon.stop(&stage.bench.app);
    stage.frame();
    assert_eq!(stage.told().len(), sent);
}

#[test]
fn a_failed_call_is_logged_once_and_never_tried_again() {
    let mut stage = Stage::new("led-broken");
    stage.bench.fake.is_led_broken.store(true, std::sync::atomic::Ordering::Relaxed);
    stage.spell(JobEnd::Done);
    assert_eq!((stage.told().len(), stage.logged()), (1, 1));
    // More work, more ends and many frames: no second call.
    stage.spell(Stage::fail());
    (0..50).for_each(|_| stage.frame());
    stage.beacon.stop(&stage.bench.app);
    assert_eq!((stage.told().len(), stage.logged()), (1, 1));
}

#[test]
fn every_sequence_of_events_ends_dark_once_stopped() {
    let mut stage = Stage::new("led-model");
    let count = EVENTS.len() as u32;
    let mut lit_at_the_end = 0;
    for length in 1..=SEQUENCE {
        for index in 0..count.pow(length) {
            stage.clear();
            let events: Vec<Event> = (0..length).map(|at| EVENTS[(index / count.pow(at) % count) as usize]).collect();
            for event in &events {
                stage.apply(*event);
                let is_lit = !stage.is_dark();
                let state = &stage.bench.app.state;
                // It shows only while the beacon holds it.
                assert_eq!(is_lit, stage.beacon.phase == Phase::Lit, "{events:?}");
                // A press, work or the setting off put it out.
                let is_pressed = matches!(event, Event::Press);
                assert!(
                    !is_lit || !(is_pressed || state.work_count() > 0 || !state.settings().has_job_led),
                    "{events:?}"
                );
            }
            // Lit and dark calls alternate, and the first lights.
            let told = stage.told();
            let is_lit: Vec<bool> = told.iter().map(|pattern| *pattern != Pattern::OFF).collect();
            assert!(is_lit.first().is_none_or(|first| *first), "{events:?}");
            assert!(is_lit.windows(2).all(|pair| pair[0] != pair[1]), "{events:?}");
            lit_at_the_end += usize::from(!stage.is_dark());
            stage.beacon.stop(&stage.bench.app);
            assert!(stage.is_dark(), "{events:?} left it lit after stop");
        }
    }
    // The sequences do reach a lit LED.
    assert!(lit_at_the_end > 100, "{lit_at_the_end}");
}
