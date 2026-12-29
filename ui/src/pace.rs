//! Screens are built on a change, not on a timer.

use std::hash::{Hash, Hasher};
use std::time::{Duration, Instant};

/// FNV-1a's start and step, for 64 bits.
const FOLD_START: u64 = 0xcbf2_9ce4_8422_2325;
const FOLD_STEP: u64 = 0x0100_0000_01b3;
/// Sizes show four digits; this many bits keep every step.
const SIZE_BITS: u32 = 14;

/// A digest of what the screens show; changes make another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp(u64);

impl Default for Stamp {
    fn default() -> Stamp {
        Stamp(FOLD_START)
    }
}

impl Hasher for Stamp {
    fn write(&mut self, bytes: &[u8]) {
        self.0 = bytes.iter().fold(self.0, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(FOLD_STEP));
    }

    fn finish(&self) -> u64 {
        self.0
    }
}

impl Stamp {
    /// This stamp with `value` folded in.
    pub fn with(mut self, value: u64) -> Stamp {
        self.write_u64(value);
        self
    }

    pub fn with_flag(self, is_set: bool) -> Stamp {
        self.with(u64::from(is_set))
    }

    /// Folds in anything hashable, such as a name.
    pub fn with_hashed(mut self, value: &(impl Hash + ?Sized)) -> Stamp {
        value.hash(&mut self);
        self
    }

    /// Folds in a size as finely as it is shown.
    pub fn with_size(self, bytes: u64) -> Stamp {
        let dropped = bytes.bit_width().saturating_sub(SIZE_BITS);
        self.with(bytes >> dropped).with(u64::from(dropped))
    }
}

/// How the screens may change while nothing is pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    /// Something moves: built once a frame.
    Moving,
    /// Something moves, with a sooner step at `until`.
    Stepping(Instant),
    /// Built when the stamp changes, or once `until` passes.
    Still { stamp: Stamp, until: Option<Instant> },
}

impl Pace {
    pub fn still(stamp: Stamp) -> Pace {
        Pace::Still { stamp, until: None }
    }
}

/// Slides where aimed; rests once its end is built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glide {
    from: i32,
    to: i32,
    /// When the slide began; none before the first aim.
    since: Option<Instant>,
    /// When the screens last built took its place.
    built: Option<Instant>,
    /// How long a slide lasts, and how often it builds.
    time: Duration,
    step: Duration,
}

impl Glide {
    /// At rest, sliding over `time` in steps of `step`.
    pub fn new(time: Duration, step: Duration) -> Glide {
        let step = if step.is_zero() { time } else { step };
        Glide { from: 0, to: 0, since: None, built: None, time, step }
    }

    /// Where the slide ends.
    pub fn target(&self) -> i32 {
        self.to
    }

    /// Slides from the last built place; first aim jumps.
    pub fn aim(&mut self, to: i32, now: Instant) {
        if self.since.is_none() {
            *self = Glide { from: to, to, since: Some(now), built: None, ..*self };
        } else if to != self.to {
            *self = Glide { from: self.place(), to, since: Some(now), built: None, ..*self };
        }
    }

    /// Starts a slide from `from` to `to` at `now`.
    pub fn restart(&mut self, from: i32, to: i32, now: Instant) {
        *self = Glide { from, to, since: Some(now), built: None, ..*self };
    }

    /// The place at `now`, slowing as it nears the end.
    pub fn at(&self, now: Instant) -> i32 {
        let Some(since) = self.since.filter(|_| !self.time.is_zero()) else { return self.to };
        let part = now.saturating_duration_since(since).as_secs_f32() / self.time.as_secs_f32();
        let eased = 1.0 - (1.0 - part.min(1.0)).powi(3);
        self.from + ((self.to - self.from) as f32 * eased).round() as i32
    }

    /// Screens built as of `now` take the place then.
    pub fn build(&mut self, now: Instant) {
        self.built = Some(now);
    }

    /// The place the screens last built show.
    pub fn place(&self) -> i32 {
        self.built.or(self.since).map_or(self.to, |at| self.at(at))
    }

    /// Next step after last build; none once ended.
    pub fn until(&self) -> Option<Instant> {
        let since = self.since.filter(|_| self.from != self.to)?;
        let end = since + self.time;
        // Not a moment from now: a step missed stays due.
        let Some(built) = self.built else { return Some(since) };
        if built >= end {
            return None;
        }
        let step = self.step.as_nanos().max(1);
        let steps = built.saturating_duration_since(since).as_nanos() / step + 1;
        let nanos = steps.saturating_mul(step).min(self.time.as_nanos());
        let offset = u64::try_from(nanos).map_or(self.time, Duration::from_nanos);
        Some(since + offset)
    }
}

/// Decides each pass whether the screens are built.
pub struct Frames {
    frame: Duration,
    /// The stamp last built; none builds the next still pass.
    built: Option<Stamp>,
    built_at: Instant,
    /// The earliest and latest deadlines reported that no build reached.
    until: Option<Instant>,
    last: Option<Instant>,
    /// One build asked for, as after work found no thread.
    retry: Option<Instant>,
    next_frame: Instant,
}

impl Frames {
    /// Moving screens build once per `frame`.
    pub fn new(frame: Duration, now: Instant) -> Frames {
        Frames { frame, built: None, built_at: now, until: None, last: None, retry: None, next_frame: now }
    }

    /// Whether to build now; `is_asked` after input or finished work.
    pub fn is_due(&mut self, pace: Pace, is_asked: bool, now: Instant) -> bool {
        let is_retry = self.retry.is_some_and(|at| now >= at);
        let reported = match pace {
            Pace::Moving => None,
            Pace::Stepping(until) => Some(until),
            Pace::Still { until, .. } => until,
        };
        let is_due = is_asked
            || is_retry
            || match pace {
                Pace::Moving => now >= self.next_frame,
                Pace::Stepping(_) => {
                    now >= self.next_frame || self.unreached(reported).min().is_some_and(|at| now >= at)
                }
                Pace::Still { stamp, .. } => {
                    self.built != Some(stamp) || self.unreached(reported).min().is_some_and(|at| now >= at)
                }
            };
        if is_due {
            (self.built_at, self.next_frame) = (now, now + self.frame);
            self.retry = self.retry.filter(|_| !is_retry);
        }
        // Kept until a build reaches them, whatever later passes report.
        let unreached = self.unreached(reported);
        (self.until, self.last) = (unreached.clone().min(), unreached.max());
        // After a moving frame the next still pass builds.
        match pace {
            Pace::Moving | Pace::Stepping(_) => self.built = None,
            Pace::Still { stamp, .. } if is_due => self.built = Some(stamp),
            Pace::Still { .. } => {}
        }
        is_due
    }

    /// The kept and `reported` deadlines after the last build.
    fn unreached(&self, reported: Option<Instant>) -> impl Iterator<Item = Instant> + Clone {
        let built_at = self.built_at;
        [self.until, self.last, reported].into_iter().flatten().filter(move |at| built_at < *at)
    }

    /// Builds once more at `at`, whatever the pace.
    pub fn retry_at(&mut self, at: Instant) {
        self.retry = Some(self.retry.map_or(at, |retry| retry.min(at)));
    }

    /// The next pass builds, whatever it shows.
    pub fn forget(&mut self) {
        self.built = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(100);
    /// A slide's length and step in these tests.
    const GLIDE_TIME: Duration = Duration::from_millis(200);
    const GLIDE_STEP: Duration = Duration::from_millis(33);
    /// Passes in a second while the screens are lit.
    const PASSES: u32 = 60;

    /// Builds over a second of passes that report `pace`.
    fn builds(frames: &mut Frames, start: Instant, pace: impl Fn(Instant) -> Pace) -> usize {
        let step = Duration::from_secs(1) / PASSES;
        (1..=PASSES).map(|i| start + step * i).filter(|now| frames.is_due(pace(*now), false, *now)).count()
    }

    #[test]
    fn an_idle_second_builds_nothing() {
        let (start, stamp) = (Instant::now(), Stamp::default().with(7));
        let mut frames = Frames::new(FRAME, start);
        assert!(frames.is_due(Pace::still(stamp), false, start));
        assert_eq!(builds(&mut frames, start, |_| Pace::still(stamp)), 0);
    }

    #[test]
    fn a_changed_stamp_builds_once() {
        let start = Instant::now();
        let mut frames = Frames::new(FRAME, start);
        let half = start + Duration::from_millis(500);
        let stamp = |now: Instant| Pace::still(Stamp::default().with(u64::from(now >= half)));
        assert!(frames.is_due(stamp(start), false, start));
        assert_eq!(builds(&mut frames, start, stamp), 1);
    }

    #[test]
    fn a_deadline_builds_once_when_it_passes() {
        let start = Instant::now();
        let mut frames = Frames::new(FRAME, start);
        let until = Some(start + Duration::from_millis(300));
        let pace = |_| Pace::Still { stamp: Stamp::default(), until };
        assert!(frames.is_due(pace(start), false, start));
        assert_eq!(builds(&mut frames, start, pace), 1);
        assert_eq!(builds(&mut frames, start + Duration::from_secs(1), pace), 0);
    }

    #[test]
    fn moving_screens_build_once_a_frame_then_once_more_still() {
        let start = Instant::now();
        let mut frames = Frames::new(FRAME, start);
        assert_eq!(builds(&mut frames, start, |_| Pace::Moving), 9);
        let later = start + Duration::from_secs(1);
        assert_eq!(builds(&mut frames, later, |_| Pace::still(Stamp::default())), 1);
    }

    #[test]
    fn a_retry_builds_once_beside_a_served_deadline() {
        let start = Instant::now();
        let mut frames = Frames::new(FRAME, start);
        let until = Some(start + Duration::from_millis(100));
        let pace = |_| Pace::Still { stamp: Stamp::default(), until };
        assert!(frames.is_due(pace(start), false, start));
        frames.retry_at(start + Duration::from_millis(600));
        assert_eq!(builds(&mut frames, start, pace), 2);
        assert_eq!(builds(&mut frames, start + Duration::from_secs(1), pace), 0);
    }

    #[test]
    fn input_and_a_forgotten_screen_build_at_once() {
        let (start, pace) = (Instant::now(), Pace::still(Stamp::default()));
        let mut frames = Frames::new(FRAME, start);
        assert!(frames.is_due(pace, false, start));
        assert!(!frames.is_due(pace, false, start));
        assert!(frames.is_due(pace, true, start));
        frames.forget();
        assert!(frames.is_due(pace, false, start));
    }

    #[test]
    fn a_glide_jumps_first_then_slides_and_rests() {
        let start = Instant::now();
        let mut glide = Glide::new(GLIDE_TIME, GLIDE_STEP);
        glide.aim(40, start);
        glide.build(start);
        assert_eq!((glide.place(), glide.until()), (40, None));
        glide.aim(100, start);
        let at = |milliseconds: u64| glide.at(start + Duration::from_millis(milliseconds));
        let path = [0, 33, 66, 100, 133, 166, 200, 400].map(at);
        assert_eq!((path[0], path[6], path[7]), (40, 100, 100));
        assert!(path.windows(2).all(|two| two[0] <= two[1]), "{path:?}");
        assert_eq!(glide.until(), Some(start), "the start waits for its build");
        // Each step lands on the next boundary, then rests.
        let built_at = |milliseconds: u64| {
            let mut built = glide;
            built.build(start + Duration::from_millis(milliseconds));
            built.until()
        };
        assert_eq!(built_at(0), Some(start + GLIDE_STEP));
        assert_eq!(built_at(40), Some(start + 2 * GLIDE_STEP));
        assert_eq!(built_at(190), Some(start + 6 * GLIDE_STEP));
        assert_eq!(built_at(199), Some(start + GLIDE_TIME));
        assert_eq!(built_at(200), None);
    }

    #[test]
    fn a_step_no_build_reached_stays_due_however_late() {
        let start = Instant::now();
        let mut glide = Glide::new(GLIDE_TIME, GLIDE_STEP);
        glide.aim(0, start);
        glide.aim(100, start);
        glide.build(start);
        assert_eq!((glide.place(), glide.until()), (0, Some(start + GLIDE_STEP)));
        glide.build(start + GLIDE_TIME * 5);
        assert_eq!((glide.place(), glide.until()), (100, None));
    }

    #[test]
    fn a_new_aim_slides_on_from_the_place_last_built() {
        let start = Instant::now();
        let mut glide = Glide::new(GLIDE_TIME, GLIDE_STEP);
        glide.aim(0, start);
        glide.aim(90, start);
        let midway = start + Duration::from_millis(66);
        glide.build(midway);
        let there = glide.place();
        // Aimed again between two builds.
        let aimed = midway + Duration::from_millis(20);
        glide.aim(10, aimed);
        assert_eq!((glide.place(), glide.target()), (there, 10));
        glide.build(aimed + GLIDE_TIME);
        assert_eq!((glide.place(), glide.until()), (10, None));
    }

    #[test]
    fn a_slide_builds_at_the_first_pass_after_each_step_and_its_end() {
        let start = Instant::now();
        let mut frames = Frames::new(FRAME, start);
        let mut glide = Glide::new(GLIDE_TIME, GLIDE_STEP);
        glide.aim(0, start);
        glide.build(start);
        // The press's pass reads the pace before its build aims.
        assert!(frames.is_due(still(glide.until()), true, start));
        glide.aim(100, start);
        glide.build(start);
        let step = Duration::from_secs(1) / PASSES;
        let passes: Vec<Instant> = (1..=PASSES).map(|i| start + step * i).collect();
        let mut built = Vec::new();
        for now in &passes {
            if frames.is_due(still(glide.until()), false, *now) {
                glide.build(*now);
                built.push((*now, glide.place()));
            }
        }
        let steps = (1..).map(|n| start + GLIDE_STEP * n).take_while(|at| *at < start + GLIDE_TIME);
        let first_after = |at: Instant| passes.iter().copied().find(|now| *now >= at);
        let mut wanted: Vec<Instant> = steps.chain([start + GLIDE_TIME]).filter_map(first_after).collect();
        wanted.dedup();
        assert_eq!(built.iter().map(|(now, _)| *now).collect::<Vec<_>>(), wanted);
        let places: Vec<i32> = built.iter().map(|(_, place)| *place).collect();
        assert!(places.windows(2).all(|two| two[0] <= two[1]) && places.last() == Some(&100), "{places:?}");
        assert_eq!(builds(&mut frames, start + Duration::from_secs(1), |_| still(glide.until())), 0);
    }

    /// Still screens that change at `until`.
    fn still(until: Option<Instant>) -> Pace {
        Pace::Still { stamp: Stamp::default(), until }
    }

    #[test]
    fn a_deadline_reported_once_builds_though_later_passes_report_none() {
        let start = Instant::now();
        let at = |milliseconds: u64| start + Duration::from_millis(milliseconds);
        let mut frames = Frames::new(FRAME, start);
        assert!(frames.is_due(still(None), true, start));
        assert!(!frames.is_due(still(Some(at(100))), false, at(50)));
        // Its source reads a later clock and finds it gone.
        assert!(!frames.is_due(still(None), false, at(99)));
        assert!(frames.is_due(still(None), false, at(120)));
        assert!(!frames.is_due(still(None), false, at(140)));
    }

    #[test]
    fn a_deadline_reported_once_builds_though_later_passes_report_a_later_one() {
        let start = Instant::now();
        let at = |milliseconds: u64| start + Duration::from_millis(milliseconds);
        let mut frames = Frames::new(FRAME, start);
        assert!(frames.is_due(still(None), true, start));
        assert!(!frames.is_due(still(Some(at(100))), false, at(50)));
        assert!(!frames.is_due(still(Some(at(300))), false, at(80)));
        assert!(frames.is_due(still(None), false, at(120)), "the first deadline");
        assert!(!frames.is_due(still(None), false, at(200)));
        assert!(frames.is_due(still(None), false, at(310)), "the second, reported once");
        assert!(!frames.is_due(still(None), false, at(400)));
    }

    #[test]
    fn a_build_at_a_deadline_leaves_it_served() {
        let start = Instant::now();
        let deadline = start + Duration::from_millis(100);
        let after = deadline + Duration::from_millis(16);
        for (reported, next) in [(Some(deadline), deadline), (Some(deadline), after), (None, deadline), (None, after)] {
            let mut frames = Frames::new(FRAME, start);
            assert!(frames.is_due(still(Some(deadline)), true, start));
            assert!(frames.is_due(still(Some(deadline)), false, deadline));
            assert!(!frames.is_due(still(reported), false, next));
        }
    }

    #[test]
    fn a_zero_time_or_step_glide_still_reaches_its_aim() {
        let start = Instant::now();
        let mut instant = Glide::new(Duration::ZERO, GLIDE_STEP);
        instant.aim(0, start);
        instant.build(start);
        instant.aim(100, start);
        instant.build(start);
        assert_eq!((instant.place(), instant.until()), (100, None));

        let mut frames = Frames::new(FRAME, start);
        let mut tight = Glide::new(GLIDE_TIME, Duration::ZERO);
        tight.aim(0, start);
        tight.build(start);
        assert!(frames.is_due(still(tight.until()), true, start));
        tight.aim(100, start);
        tight.build(start);
        assert!(tight.until().is_some_and(|at| at > start));
        let end = start + GLIDE_TIME;
        assert!(frames.is_due(still(tight.until()), false, end));
        tight.build(end);
        assert_eq!((tight.place(), tight.until()), (100, None));
    }

    #[test]
    fn every_folded_value_shows_in_the_stamp() {
        let base = Stamp::default();
        assert_ne!(base.with(1), base.with(2));
        assert_ne!(base.with(1).with(2), base.with(2).with(1));
        assert_ne!(base.with_hashed("ab").with_hashed("c"), base.with_hashed("a").with_hashed("bc"));
        assert_ne!(base.with_flag(false), base);
    }

    #[test]
    fn a_size_changes_its_stamp_when_its_shown_text_can() {
        let base = Stamp::default();
        // 1023.9 MB and 1024.0 MB differ in the last digit.
        let (mb, tenth) = (1 << 20, (1 << 20) / 10);
        assert_ne!(base.with_size(1023 * mb + 9 * tenth), base.with_size(1024 * mb));
        assert_eq!(base.with_size(4 << 30), base.with_size((4 << 30) + 1000));
        assert_ne!(base.with_size(1000), base.with_size(1001));
    }

    #[test]
    fn stepping_pace_builds_at_slide_rate_then_drops_back_to_frame_rate() {
        let start = Instant::now();
        let mut frames = Frames::new(FRAME, start);
        let mut glide = Glide::new(GLIDE_TIME, GLIDE_STEP);
        glide.restart(-60, 0, start);
        assert!(frames.is_due(Pace::Moving, true, start));
        glide.build(start);
        assert_eq!(glide.place(), -60);
        let step = Duration::from_secs(1) / PASSES;
        let mut fast = 0;
        for i in 1..=15 {
            let now = start + step * i;
            let pace = glide.until().map_or(Pace::Moving, Pace::Stepping);
            if frames.is_due(pace, false, now) {
                glide.build(now);
                fast += 1;
            }
        }
        assert!(fast >= 6 && glide.place() == 0 && glide.until().is_none(), "fast={fast}");
        let after = start + step * 15;
        assert_eq!(builds(&mut frames, after, |_| Pace::Moving), 8);
    }
}
