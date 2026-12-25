//! The plan in simulated time, then its thread.

use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;
use crate::period::{DARK_STEP, FRAME, LID_LISTEN_STEP};
use crate::tests::Gate;

const TICK: Duration = Duration::from_millis(1);

/// The plan, its thread and the loop, tick by tick.
struct Sim {
    plan: Plan,
    start: Instant,
    now: Instant,
    /// The loop's next pass, and the time between two.
    pass_at: Option<Instant>,
    pass_every: Duration,
    turn: u32,
    /// When the thread wakes unasked, if at all.
    wakes_at: Option<Instant>,
    /// Calls not back yet: whose thread, and until when.
    busy: Vec<(Task, u32, Instant)>,
    /// How long a call of this task takes.
    slow: Option<(Task, Duration)>,
    starts: usize,
    wakes: usize,
    ran: Vec<(Task, Duration)>,
}

impl Sim {
    fn passing(every: Duration) -> Sim {
        let now = Instant::now();
        Sim {
            plan: Plan::new(now),
            start: now,
            now,
            pass_at: Some(now),
            pass_every: every,
            turn: 0,
            wakes_at: None,
            busy: Vec::new(),
            slow: None,
            starts: 0,
            wakes: 0,
            ran: Vec::new(),
        }
    }

    /// The thread of `turn` runs until it rests or hangs.
    fn go_on(&mut self, turn: u32) {
        self.wakes_at = if turn == self.turn { None } else { self.wakes_at };
        loop {
            match self.plan.next(turn, self.now) {
                Step::Run(task) => {
                    self.ran.push((task, self.now.duration_since(self.start)));
                    if let Some((_, long)) = self.slow.filter(|(slow, _)| *slow == task) {
                        self.busy.push((task, turn, self.now + long));
                        return;
                    }
                    self.plan.returned(task, turn);
                }
                Step::Rest(pause) => {
                    self.wakes_at = pause.map(|pause| self.now + pause);
                    return;
                }
                Step::End => return self.plan.ended(turn),
            }
        }
    }

    fn is_resting(&self) -> bool {
        !self.busy.iter().any(|(_, turn, _)| *turn == self.turn)
    }

    fn order(&mut self, task: Task) {
        if self.plan.order(task) && self.is_resting() {
            self.wakes += 1;
            self.go_on(self.turn);
        }
    }

    fn pass(&mut self) {
        let passed = self.plan.pass(self.now);
        if let Some(turn) = passed.starts {
            self.starts += 1;
            self.turn = turn;
            self.go_on(turn);
        } else if passed.wakes && self.is_resting() {
            self.wakes += 1;
            self.go_on(self.turn);
        }
    }

    /// Lets `time` go by.
    fn run(&mut self, time: Duration) {
        let end = self.now + time;
        while self.now < end {
            self.now += TICK;
            let now = self.now;
            let back: Vec<_> = self.busy.extract_if(.., |(_, _, until)| *until <= now).collect();
            for (task, turn, _) in back {
                let is_late = self.plan.returned(task, turn);
                self.go_on(turn);
                if is_late && self.is_resting() {
                    self.go_on(self.turn);
                }
            }
            if self.wakes_at.is_some_and(|at| at <= now) {
                self.wakes += 1;
                self.go_on(self.turn);
            }
            if self.pass_at.is_some_and(|at| at <= now) {
                self.pass_at = Some(now + self.pass_every);
                self.pass();
            }
        }
    }

    fn count(&self, task: Task) -> usize {
        self.ran.iter().filter(|(ran, _)| *ran == task).count()
    }

    fn last(&self, task: Task) -> Option<Duration> {
        self.ran.iter().rev().find(|(ran, _)| *ran == task).map(|(_, at)| *at)
    }
}

#[test]
fn ten_seconds_start_one_thread_that_wakes_four_times_a_second() {
    // Lit, dark, listening for keys, and under a closed lid.
    for every in [FRAME, DARK_STEP, LID_LISTEN_STEP, LID_EVERY] {
        let mut sim = Sim::passing(every);
        sim.run(TICK);
        let (started, woken) = (sim.ran.len(), sim.wakes);
        assert_eq!((sim.starts, started, woken), (1, 3, 0), "everything is read at once");
        sim.run(Duration::from_secs(10));
        assert_eq!(sim.starts, 1, "passes {every:?} apart");
        assert_eq!(sim.wakes, 40, "passes {every:?} apart");
        assert_eq!([Task::Lid, Task::Status, Task::Card].map(|task| sim.count(task)), [41, 11, 11]);
    }
}

#[test]
fn nothing_wakes_while_nobody_reads_the_answers() {
    let mut sim = Sim::passing(FRAME);
    sim.run(Duration::from_secs(2));
    sim.pass_at = None;
    sim.run(UNWATCHED + LID_EVERY);
    let (wakes, ran) = (sim.wakes, sim.ran.len());
    sim.run(Duration::from_secs(600));
    assert_eq!((sim.wakes, sim.ran.len(), sim.starts), (wakes, ran, 1), "behind HOME the thread rests");
    // Back from there, every reading is old.
    sim.pass_at = Some(sim.now);
    sim.run(TICK);
    assert_eq!(sim.ran.len(), ran + 3);
    // Missed periods are not made up for.
    sim.run(Duration::from_secs(1));
    assert_eq!(sim.count(Task::Lid), sim.ran.len() - sim.count(Task::Status) - sim.count(Task::Card));
    assert_eq!(sim.ran.len(), ran + 3 + 6);
}

#[test]
fn a_changed_lid_is_known_within_its_period_and_a_pass() {
    for every in [Duration::from_millis(17), DARK_STEP, LID_LISTEN_STEP, LID_EVERY] {
        let mut worst = Duration::ZERO;
        for changed in 0..500 {
            let mut sim = Sim::passing(every);
            let changed = Duration::from_millis(1000 + changed);
            sim.run(changed);
            // Known at the pass after the first later read.
            let known = loop {
                sim.run(TICK);
                let at = sim.now.duration_since(sim.start);
                let mut lids = sim.ran.iter().filter(|(task, _)| *task == Task::Lid);
                if sim.pass_at == Some(sim.now + every) && lids.any(|(_, read)| *read > changed && *read < at) {
                    break at;
                }
            };
            worst = worst.max(known.checked_sub(changed).unwrap());
        }
        assert!(worst <= LID_EVERY + every + TICK, "passes {every:?} apart: {worst:?}");
    }
}

#[test]
fn an_order_runs_at_once_and_leaves_the_periods_alone() {
    let mut sim = Sim::passing(FRAME);
    sim.run(Duration::from_millis(100));
    let ordered = sim.now.duration_since(sim.start);
    sim.order(Task::Lid);
    assert_eq!(sim.last(Task::Lid), Some(ordered));
    sim.run(Duration::from_millis(200));
    assert_eq!(sim.last(Task::Lid), Some(LID_EVERY + TICK), "the period goes on as before");
    // Ordered with nobody passing, it still runs.
    sim.pass_at = None;
    sim.run(Duration::from_secs(5));
    sim.order(Task::Status);
    assert_eq!(sim.last(Task::Status), Some(sim.now.duration_since(sim.start)));
}

#[test]
fn the_backlight_goes_before_all_that_waits() {
    let mut sim = Sim::passing(FRAME);
    sim.run(Duration::from_millis(100));
    sim.slow = Some((Task::Status, Duration::from_millis(10)));
    sim.order(Task::Status);
    for task in [Task::Card, Task::Lid, Task::Speed, Task::Light] {
        sim.order(task);
    }
    let ran = sim.ran.len();
    sim.run(Duration::from_millis(10));
    let after: Vec<_> = sim.ran[ran..].iter().map(|(task, _)| *task).collect();
    assert_eq!(after, [Task::Light, Task::Speed, Task::Lid, Task::Card]);
}

#[test]
fn a_service_that_hangs_holds_up_only_itself() {
    for hung in Task::ALL {
        let mut sim = Sim::passing(FRAME);
        sim.run(Duration::from_secs(2));
        sim.slow = Some((hung, Duration::from_secs(5)));
        sim.order(hung);
        let ran = sim.count(hung);
        sim.run(Duration::from_secs(4));
        assert_eq!(sim.count(hung), ran, "{hung:?} is not asked again while it hangs");
        for (other, every) in Task::ALL.into_iter().filter_map(|task| Some((task, task.every()?))) {
            if other == hung {
                continue;
            }
            let since: Vec<_> = sim.ran.iter().filter(|(task, _)| *task == other).map(|(_, at)| *at).collect();
            let gap = since.windows(2).map(|pair| pair[1].saturating_sub(pair[0])).max().unwrap();
            let most = every + SERVICE_PATIENCE + FRAME;
            assert!(gap <= most, "{other:?} waited {gap:?} for {hung:?}");
        }
        assert_eq!(sim.starts, 2, "one thread hangs, one goes on");
        let turn = sim.turn;
        sim.order(hung);
        let next = Task::ALL[(hung as usize + 1) % Task::ALL.len()];
        sim.order(next);
        assert_eq!(sim.last(next), Some(sim.now.duration_since(sim.start)));
        // It answers after all, and is asked again.
        sim.slow = None;
        sim.run(Duration::from_secs(2));
        assert!(sim.count(hung) > ran, "{hung:?} is asked again");
        assert_eq!((sim.starts, sim.turn), (2, turn), "the thread that hung took no part again");
    }
}

#[test]
fn an_order_waits_a_few_frames_at_most_behind_a_slow_call() {
    let frame = Duration::from_millis(17);
    for (long, starts) in [(20, 1), (30, 1), (100, 2), (249, 2), (3000, 2)] {
        let long = Duration::from_millis(long);
        for slow in [Task::Card, Task::Status, Task::Lid] {
            let mut sim = Sim::passing(frame);
            sim.run(Duration::from_secs(2));
            sim.slow = Some((slow, long));
            sim.order(slow);
            let ordered = sim.now.duration_since(sim.start);
            sim.order(Task::Light);
            sim.run(Duration::from_millis(200));
            let waited = sim.last(Task::Light).unwrap().checked_sub(ordered).unwrap();
            assert!(waited <= long.min(ORDER_PATIENCE + frame), "light waited {waited:?} for {slow:?}");
            assert_eq!(sim.starts, starts, "{slow:?} took {long:?}");
        }
    }
    // Without another's order, a call that slow brings no thread.
    let mut sim = Sim::passing(frame);
    sim.slow = Some((Task::Card, Duration::from_millis(200)));
    for _ in 0..5 {
        sim.run(Duration::from_secs(1));
        sim.order(Task::Card);
        sim.plan.order(Task::Card);
    }
    assert_eq!(sim.starts, 1);
}

#[test]
fn a_pass_wakes_the_thread_however_late_its_time_is() {
    let start = Instant::now();
    let mut plan = Plan::new(start);
    let turn = plan.pass(start).starts.unwrap();
    while let Step::Run(task) = plan.next(turn, start) {
        plan.returned(task, turn);
    }
    // The thread takes the lock first, past the limit.
    assert_eq!(plan.next(turn, start + UNWATCHED), Step::Rest(None));
    let read = (start + UNWATCHED).checked_sub(Duration::from_nanos(1)).unwrap();
    assert_eq!(plan.pass(read), Passed { wakes: true, starts: None });
    assert!(matches!(plan.next(turn, read), Step::Run(Task::Lid)));
}

#[test]
fn closing_sends_light_and_speed_and_waits_for_no_hung_call() {
    let mut sim = Sim::passing(FRAME);
    sim.run(Duration::from_secs(1));
    sim.slow = Some((Task::Card, Duration::from_millis(10)));
    sim.order(Task::Card);
    for task in Task::ALL {
        sim.plan.order(task);
    }
    sim.plan.is_closing = true;
    let ran = sim.ran.len();
    sim.run(Duration::from_millis(10));
    let last: Vec<_> = sim.ran[ran..].iter().map(|(task, _)| *task).collect();
    assert_eq!(last, [Task::Light, Task::Speed], "nothing takes the radio again");
    assert!(!sim.plan.is_staffed, "the thread ended");
    sim.run(Duration::from_secs(1));
    assert_eq!(sim.starts, 1, "a closing app starts no other");

    let mut sim = Sim::passing(FRAME);
    sim.slow = Some((Task::Card, Duration::from_secs(60)));
    sim.run(TICK);
    sim.plan.is_closing = true;
    let is_awaited = |sim: &Sim| sim.plan.is_staffed && !is_hung(sim.plan.call, sim.now, SERVICE_PATIENCE);
    assert!(is_awaited(&sim));
    sim.run(SERVICE_PATIENCE);
    assert!(!is_awaited(&sim), "a hung call holds up no exit");
}

/// Real threads, or none free.
#[derive(Default)]
struct Hires {
    starts: AtomicUsize,
    is_full: AtomicBool,
}

impl Threads for Hires {
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    fn spawn(&self, worker: Worker, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
        assert_eq!(worker, Worker::Standing);
        if self.is_full.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.starts.fetch_add(1, Ordering::AcqRel);
        drop(std::thread::spawn(work));
        Ok(())
    }
}

/// Waits for `done`, passing meanwhile as the loop does.
fn pass_until(done: impl Fn() -> bool, mut pass: impl FnMut()) {
    while !done() {
        pass();
        std::thread::yield_now();
    }
}

#[test]
fn a_real_thread_carries_out_orders_and_ends_when_told() {
    let (standing, hires, ran) = (Arc::new(Standing::default()), Hires::default(), Arc::new(AtomicUsize::new(0)));
    let run = || {
        let ran = ran.clone();
        move |task| {
            if task == Task::Status {
                ran.fetch_add(1, Ordering::AcqRel);
            }
        }
    };
    // Ordered: a slow machine may let the period lapse.
    standing.order(Task::Status);
    // No thread was free; the next pass tries again.
    hires.is_full.store(true, Ordering::Relaxed);
    standing.pass(&hires, Instant::now(), run);
    assert!(!standing.is_ending(Instant::now()));
    hires.is_full.store(false, Ordering::Relaxed);
    standing.pass(&hires, Instant::now(), run);
    pass_until(|| ran.load(Ordering::Acquire) >= 1, || {});
    let read = ran.load(Ordering::Acquire);
    standing.order(Task::Status);
    pass_until(|| ran.load(Ordering::Acquire) > read, || {});
    standing.close();
    pass_until(|| !standing.is_ending(Instant::now()), || {});
    assert_eq!(hires.starts.load(Ordering::Acquire), 1);
}

#[test]
fn a_panic_or_a_hung_call_brings_a_new_thread() {
    let (standing, hires) = (Arc::new(Standing::default()), Hires::default());
    let (gate, lids) = (Arc::new(Gate::open()), Arc::new(AtomicUsize::new(0)));
    gate.close();
    let run = || {
        let (gate, lids) = (gate.clone(), lids.clone());
        move |task| match task {
            Task::Lid => assert!(lids.fetch_add(1, Ordering::AcqRel) > 0, "simulated panic"),
            Task::Status => gate.pass(),
            Task::Light | Task::Speed | Task::Pad | Task::Card => {}
        }
    };
    let (start, pass) = (Instant::now(), |now| standing.pass(&hires, now, run));
    standing.order(Task::Lid);
    standing.order(Task::Status);
    // At a time that stands still, no call hangs.
    pass_until(|| gate.calls() == 1, || pass(start));
    assert_eq!(hires.starts.load(Ordering::Acquire), 2, "the panic ended the first thread");
    assert!(standing.is_running(Task::Status));
    // The status hangs; the lid is still read.
    let (late, read) = (Instant::now() + SERVICE_PATIENCE, lids.load(Ordering::Acquire));
    pass(late);
    standing.order(Task::Lid);
    pass_until(|| lids.load(Ordering::Acquire) > read, || {});
    assert_eq!(hires.starts.load(Ordering::Acquire), 3);
    gate.release();
    pass_until(|| !standing.is_running(Task::Status), || {});
}
