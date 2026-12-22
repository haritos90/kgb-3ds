//! The Titles filter strips, driven by a clock in hand.

use std::time::{Duration, Instant};

use server::config::Filter;
use server::platform::Media;
use ui::model::{Bottom, BottomScreen, Key, Tab, Top, TopScreen, Touch};
use ui::pace::{Frames, Pace, Stamp};
use ui::screens::{title_chips_rest, title_pills_rest};

use super::on;
use crate::language;
use crate::nav::titles::uninstall::Sheet;
use crate::period::{CURSOR_REST, FRAME, SLIDE, SLIDE_STEP};
use crate::platform::Platform;
use crate::tests::Bench;
use crate::whole::FsExt;

/// A vertical blank: lit screens pass no oftener.
const BLANK: Duration = Duration::from_micros(16_667);
/// Passes a blank apart for this long settle any slide.
const SETTLE: Duration = Duration::from_millis(400);
/// Longer than a cursor rest, so saves are measured.
const DWELL: Duration = Duration::from_millis(350);
/// First save-measured game ID used on a populated card.
const FIRST_GAME: u64 = 0x0004_0000_0020_0000;
/// Builds allowed beyond the press's own and one per step.
const SPARE_BUILDS: usize = 2;
/// Schedules drawn of each kind.
const DRAWS: usize = 4;
/// The schedules' first seed.
const SEED: u64 = 0x5eed_0f57_1a95;

/// How both strips stand in one build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Strips {
    filter: usize,
    pills: i32,
    chips: i32,
    /// Both stand where they rest for the filter.
    is_rest: bool,
}

fn strips((top, bottom): &(TopScreen, BottomScreen)) -> Strips {
    let (Top::Titles(list), Bottom::TitlePanel(panel)) = (&top.body, &bottom.body) else { panic!("not Titles") };
    assert_eq!(list.filter, panel.filter, "both strips light one filter");
    let language = language::current();
    let pills = title_pills_rest(language.locale(), &list.counts, list.filter, &list.search, list.shift);
    let chips = title_chips_rest(language, panel.filter, panel.shift);
    let is_rest = (pills, chips) == (list.shift, panel.shift);
    Strips { filter: list.filter.index(), pills: list.shift, chips: panel.shift, is_rest }
}

/// `filter`'s place among the chips.
fn place(filter: Filter) -> usize {
    Filter::ALL.iter().position(|each| *each == filter).unwrap()
}

/// What the pace says, read as the loop reads it.
fn pace(bench: &Bench) -> Pace {
    bench.nav.pace(&bench.app, &bench.view)
}

/// Where the pass that takes a press reads the pace.
#[derive(Clone, Copy, Debug)]
enum Order {
    /// Before its build, as the loop does.
    Before,
    After,
}

/// The frame loop on Titles, with a clock in hand.
struct Run {
    bench: Bench,
    frames: Frames,
    now: Instant,
    shown: (TopScreen, BottomScreen),
    /// Builds since the last press, the press's own included.
    builds: usize,
}

impl Run {
    fn new(name: &str) -> Run {
        let mut bench = on(name, Tab::Titles);
        let now = Instant::now();
        let mut frames = Frames::new(FRAME, now);
        assert!(frames.is_due(pace(&bench), true, now));
        let shown = bench.screens_at(now);
        Run { bench, frames, now, shown, builds: 0 }
    }

    /// Builds the screens as a frame `lag` into this pass.
    fn build(&mut self, lag: Duration) {
        self.shown = self.bench.screens_at(self.now + lag);
        self.builds += 1;
    }

    /// A pass `gap` after the last, building `lag` into it.
    fn pass(&mut self, gap: Duration, lag: Duration) -> Pace {
        self.now += gap;
        let pace = pace(&self.bench);
        if self.frames.is_due(pace, false, self.now) {
            self.build(lag);
        }
        pace
    }

    /// A pass that takes `input`, then builds `lag` into it.
    fn take(&mut self, input: impl FnOnce(&mut Bench), (gap, lag): (Duration, Duration), order: Order) {
        self.now += gap;
        input(&mut self.bench);
        self.builds = 0;
        if let Order::After = order {
            self.build(lag);
        }
        assert!(self.frames.is_due(pace(&self.bench), true, self.now));
        if let Order::Before = order {
            self.build(lag);
        }
    }

    /// Passes a blank apart until any slide has ended.
    fn settle(&mut self) -> Strips {
        let end = self.now + SETTLE;
        while self.now < end {
            self.pass(BLANK, Duration::ZERO);
        }
        strips(&self.shown)
    }

    /// Chooses `filter` by its chip and lets the strips rest.
    fn choose(&mut self, filter: usize) {
        self.take(|bench| _ = bench.tap(Touch::Filter(filter)), (BLANK, Duration::ZERO), Order::Before);
        assert_eq!(self.settle(), Strips { filter, is_rest: true, ..strips(&self.shown) });
    }
}

#[test]
fn a_build_longer_than_the_slide_still_leaves_both_strips_at_rest() {
    let mut run = Run::new("strips-long-build");
    for order in [Order::Before, Order::After] {
        // Reached from the left: System whole, Homebrew peeking.
        run.choose(place(Filter::All));
        run.choose(place(Filter::System));
        run.take(|bench| _ = bench.press(Key::Right), (BLANK, Duration::ZERO), order);
        let start = strips(&run.shown);
        assert!(!start.is_rest, "the press builds the slide's start");
        // That build outlasts the slide; no key follows.
        run.pass(SLIDE + BLANK, Duration::ZERO);
        let rested = run.settle();
        assert_eq!((rested.filter, rested.is_rest), (place(Filter::Homebrew), true), "{order:?}: {start:?}");
    }
}

#[test]
fn the_pace_read_before_or_after_the_aim_builds_the_same() {
    let mut run = Run::new("strips-order");
    let late = [SLIDE + BLANK, BLANK, BLANK];
    let close = [SLIDE_STEP / 2, SLIDE_STEP * 2, BLANK, BLANK, SLIDE, BLANK];
    for gaps in [&late[..], &close[..]] {
        let mut built = Vec::new();
        for order in [Order::Before, Order::After] {
            run.choose(place(Filter::All));
            run.take(|bench| _ = bench.press(Key::Left), (BLANK, Duration::ZERO), order);
            let mut seen = vec![strips(&run.shown)];
            for gap in gaps {
                let before = run.builds;
                run.pass(*gap, Duration::ZERO);
                if run.builds > before {
                    seen.push(strips(&run.shown));
                }
            }
            assert_eq!(seen.last().map(|last| last.is_rest), Some(true), "{order:?}: {seen:?}");
            built.push(seen);
        }
        assert_eq!(built[0], built[1], "{gaps:?}");
    }
}

/// A seeded source of schedules.
struct Draw(u64);

impl Draw {
    /// A number below `bound`.
    fn below(&mut self, bound: u64) -> u64 {
        // xorshift64
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % bound.max(1)
    }

    /// A time from `low` to below `high`.
    fn between(&mut self, low: Duration, high: Duration) -> Duration {
        let span = u64::try_from(high.saturating_sub(low).as_micros()).unwrap();
        low + Duration::from_micros(self.below(span))
    }
}

/// How the passes after a press fall.
#[derive(Clone, Copy, Debug)]
enum Schedule {
    /// Passes closer together than a step.
    Dense,
    /// Passes a step or more apart.
    Sparse,
    /// Blanks apart; the build before pass `n` outlasts the slide.
    OneLong(usize),
    /// Exactly on each step and on the end.
    OnSteps,
}

impl Schedule {
    /// Each kind, with the long build before every slide pass.
    fn all() -> impl Iterator<Item = Schedule> {
        let longs = (1..=SLIDE.as_micros().div_ceil(BLANK.as_micros()) as usize).map(Schedule::OneLong);
        [Schedule::Dense, Schedule::Sparse, Schedule::OnSteps].into_iter().chain(longs)
    }

    /// Each pass's gap and its build's lag, the press first.
    fn passes(self, draw: &mut Draw) -> Vec<(Duration, Duration)> {
        let ms = Duration::from_millis;
        let gaps: Vec<Duration> = match self {
            Schedule::Dense => (0..30).map(|_| draw.between(ms(1), ms(20))).collect(),
            Schedule::Sparse => (0..8).map(|_| draw.between(ms(30), ms(120))).collect(),
            Schedule::OneLong(at) => {
                (0..20).map(|i| if i == at { draw.between(SLIDE, ms(600)) } else { BLANK }).collect()
            }
            Schedule::OnSteps => {
                let steps = (SLIDE.as_micros() / SLIDE_STEP.as_micros()) as usize;
                let to_end = SLIDE.saturating_sub(SLIDE_STEP * steps as u32);
                [BLANK].into_iter().chain(vec![SLIDE_STEP; steps]).chain([to_end, BLANK]).collect()
            }
        };
        // A build reads its clock early, before the next pass.
        let mut lag = |next: Option<&Duration>| {
            let room = next.copied().unwrap_or(BLANK).min(BLANK);
            let micros = draw.below(room.as_micros() as u64);
            if let Schedule::OnSteps = self { Duration::ZERO } else { Duration::from_micros(micros) }
        };
        let lags: Vec<Duration> = (0..gaps.len()).map(|i| lag(gaps.get(i + 1))).collect();
        gaps.into_iter().zip(lags).collect()
    }
}

#[test]
fn every_filter_change_ends_at_rest_however_the_passes_fall() {
    let mut run = Run::new("strips-schedules");
    let mut draw = Draw(SEED);
    let steps = SLIDE.as_micros().div_ceil(SLIDE_STEP.as_micros()) as usize;
    let mut slid = 0;
    for schedule in Schedule::all().flat_map(|schedule| [schedule; DRAWS]) {
        for (from, key, order) in (0..Filter::ALL.len()).flat_map(|from| {
            [Key::Left, Key::Right]
                .into_iter()
                .flat_map(move |key| [(from, key, Order::Before), (from, key, Order::After)])
        }) {
            run.choose(from);
            let passes = schedule.passes(&mut draw);
            run.take(|bench| _ = bench.press(key), passes[0], order);
            let start = strips(&run.shown);
            passes[1..].iter().for_each(|(gap, lag)| _ = run.pass(*gap, *lag));
            let rested = run.settle();
            let to = (from + if key == Key::Right { 1 } else { Filter::ALL.len() - 1 }) % Filter::ALL.len();
            let case = format!("{schedule:?} from {from} by {key:?}, pace {order:?}: {start:?} to {rested:?}");
            assert_eq!((rested.filter, rested.is_rest), (to, true), "{case}");
            assert!(run.builds <= 1 + steps + SPARE_BUILDS, "{case}: {} builds", run.builds);
            slid += usize::from(start != rested);
        }
    }
    assert!(slid > 0, "the strips slid");
}

/// The stamp a still pace carries.
fn stamp(pace: Pace) -> Stamp {
    match pace {
        Pace::Still { stamp, .. } => stamp,
        Pace::Moving => panic!("the Titles tab moves"),
    }
}

#[test]
fn a_settled_titles_tab_asks_for_no_build() {
    let mut run = Run::new("strips-settled");
    run.take(|bench| _ = bench.press(Key::Left), (BLANK, Duration::ZERO), Order::Before);
    let start = strips(&run.shown);
    let rested = run.settle();
    assert!(!start.is_rest && rested.is_rest, "{start:?} slid to {rested:?}");
    let builds = run.builds;
    let end = run.now + Duration::from_secs(10);
    let mut stamps = vec![stamp(pace(&run.bench))];
    while run.now < end {
        stamps.push(stamp(run.pass(BLANK, Duration::ZERO)));
    }
    // Only the wall clock's minute may turn meanwhile.
    let turns = stamps.windows(2).filter(|two| two[0] != two[1]).count();
    assert_eq!(run.builds - builds, turns);
}

/// Titles with `count` SD games, rested past `CURSOR_REST`.
fn populated(name: &str, count: u64) -> Run {
    let mut run = Run::new(name);
    run.bench.list_titles((0..count).map(|n| FIRST_GAME + n), Media::Sd);
    run.take(|_| {}, (BLANK, Duration::ZERO), Order::Before);
    run.pass(DWELL, Duration::ZERO);
    // Pick up the finished save measure, as the loop does.
    run.take(|_| {}, (BLANK, Duration::ZERO), Order::Before);
    run
}

/// Drives real 60 Hz passes until settled or `SETTLE` passes.
fn settle_real_clock(bench: &mut Bench, frames: &mut Frames, mut shown: (TopScreen, BottomScreen)) -> Strips {
    let end = Instant::now() + SETTLE;
    while Instant::now() < end {
        std::thread::sleep(BLANK);
        let now = Instant::now();
        if frames.is_due(pace(bench), false, now) {
            shown = bench.screens_at(now);
            if strips(&shown).is_rest {
                break;
            }
        }
    }
    strips(&shown)
}

#[test]
fn populated_sd_filter_switches_settle_after_save_dwell_real_clock() {
    let mut bench = on("strips-real-clock", Tab::Titles);
    bench.list_titles([FIRST_GAME], Media::Sd);
    let mut frames = Frames::new(FRAME, Instant::now());
    let start = Instant::now();
    assert!(frames.is_due(pace(&bench), true, start));
    let _ = bench.screens_at(start);
    // Real dwell past cursor rest runs and finishes save measurement.
    std::thread::sleep(CURSOR_REST + Duration::from_millis(50));
    let measured = Instant::now();
    assert!(frames.is_due(pace(&bench), false, measured));
    let _ = bench.screens_at(measured);
    let taken = Instant::now();
    assert!(frames.is_due(pace(&bench), true, taken));
    let _ = bench.screens_at(taken);
    for (key, target) in [(Key::Left, Filter::Homebrew), (Key::Right, Filter::All)] {
        bench.press(key);
        let pressed = Instant::now();
        assert!(frames.is_due(pace(&bench), true, pressed));
        let shown = bench.screens_at(pressed);
        assert!(!strips(&shown).is_rest, "{key:?} starts sliding");
        let rested = settle_real_clock(&mut bench, &mut frames, shown);
        assert_eq!((rested.filter, rested.is_rest), (place(target), true), "{key:?}");
    }
}

#[test]
fn populated_sd_switches_both_ways_settle_after_save_rest() {
    let mut run = populated("strips-populated-both", 8);
    for (key, target) in [(Key::Left, Filter::Homebrew), (Key::Right, Filter::All)] {
        run.take(|bench| _ = bench.press(key), (BLANK, Duration::ZERO), Order::Before);
        assert!(!strips(&run.shown).is_rest, "{key:?} starts sliding");
        let rested = run.settle();
        assert_eq!((rested.filter, rested.is_rest), (place(target), true), "{key:?}");
        run.pass(DWELL, Duration::ZERO);
    }
}

#[test]
fn populated_sd_subpage_return_mid_slide_settles_after_save_rest() {
    let mut run = populated("strips-populated-subpage", 8);
    for key in [Key::A, Key::X, Key::Y] {
        run.take(|bench| _ = bench.press(Key::Left), (BLANK, Duration::ZERO), Order::Before);
        assert!(!strips(&run.shown).is_rest, "slide begins before {key:?}");
        run.take(|bench| _ = bench.press(key), (BLANK, Duration::ZERO), Order::Before);
        for _ in 0..4 {
            run.pass(BLANK, Duration::ZERO);
        }
        run.take(|bench| _ = bench.press(Key::B), (BLANK, Duration::ZERO), Order::Before);
        let rested = run.settle();
        assert_eq!((rested.filter, rested.is_rest), (place(Filter::Homebrew), true), "after {key:?}");
        run.take(|bench| _ = bench.press(Key::Right), (BLANK, Duration::ZERO), Order::Before);
        let back = run.settle();
        assert_eq!((back.filter, back.is_rest), (place(Filter::All), true), "return from {key:?}");
    }
}

#[test]
fn populated_sd_reload_changing_counts_mid_slide_settles_after_save_rest() {
    let mut run = populated("strips-populated-reload", 4);
    run.take(|bench| _ = bench.press(Key::Left), (BLANK, Duration::ZERO), Order::Before);
    assert!(!strips(&run.shown).is_rest);
    run.pass(SLIDE_STEP, Duration::ZERO);
    run.bench.fake.listing().forget();
    run.bench.list_titles((0..150).map(|n| FIRST_GAME + n), Media::Sd);
    run.bench.nav.titles.reload();
    run.pass(BLANK, Duration::ZERO);
    let rested = run.settle();
    assert_eq!((rested.filter, rested.is_rest), (place(Filter::Homebrew), true));
    let Top::Titles(list) = &run.shown.0.body else { panic!("not Titles") };
    assert_eq!(list.counts[place(Filter::All)], 150);
}

#[test]
fn a_finished_removal_re_aims_and_settles_filter_strips() {
    let mut run = Run::new("strips-removal-reaim");
    run.bench.list_titles([], Media::Sd);
    run.bench.app.sd.mkdirs("/3ds").unwrap();
    for n in 0..10 {
        run.bench.app.sd.write_all(&format!("/3ds/app{n:02}.3dsx"), b"3DSX").unwrap();
    }
    run.bench.nav.titles.reload_homebrew();
    // Initial homebrew scan runs, then its reading applies.
    run.take(|_| {}, (BLANK, Duration::ZERO), Order::Before);
    run.take(|_| {}, (BLANK, Duration::ZERO), Order::Before);
    run.choose(place(Filter::Homebrew));
    let before = strips(&run.shown);
    let Top::Titles(list) = &run.shown.0.body else { panic!("not Titles") };
    assert_eq!(list.counts[place(Filter::Homebrew)], 10);
    // Drop one program so Homebrew narrows to 9.
    run.bench.app.sd.remove_file("/3ds/app00.3dsx").unwrap();
    let sheet =
        Sheet { name: "app00".into(), icon: None, ticks: Vec::new(), game: None, icons: Some(0), expected: None };
    run.bench.nav.titles.uninstall(&run.bench.app, sheet);
    // Removal finishes, homebrew rescans, then strips re-aim and settle.
    run.take(|_| {}, (BLANK, Duration::ZERO), Order::Before);
    run.take(|_| {}, (BLANK, Duration::ZERO), Order::Before);
    let after = run.settle();
    let Top::Titles(list) = &run.shown.0.body else { panic!("not Titles") };
    assert_eq!(list.counts[place(Filter::Homebrew)], 9);
    assert_eq!((after.filter, after.is_rest), (place(Filter::Homebrew), true));
    assert!(after.pills < before.pills, "narrower count pulls pills left: {before:?} -> {after:?}");
}
