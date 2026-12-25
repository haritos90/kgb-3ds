use super::*;

fn largest_step(readings: &[TimeLeft]) -> u64 {
    readings
        .windows(2)
        .filter_map(|pair| match (pair[0].seconds, pair[1].seconds) {
            (Some(before), Some(after)) => Some(before.abs_diff(after)),
            _ => None,
        })
        .max()
        .unwrap_or(0)
}

fn readings(trace: &[(f64, u64, u64)]) -> Vec<TimeLeft> {
    let mut eta = Eta::default();
    let unknown = |elapsed, done, total| {
        let mut eta = Eta::default();
        eta.update(Progress { elapsed: Duration::from_secs(elapsed), done, total, base: 0 }).seconds
    };
    assert_eq!(unknown(0, 0, 0), None);
    assert_eq!(unknown(1, 10, 0), None);
    assert_eq!(unknown(1, 0, 100), None);
    trace
        .iter()
        .map(|&(at, done, total)| eta.update(Progress { elapsed: Duration::from_secs_f64(at), done, total, base: 0 }))
        .collect()
}

fn check_trace(trace: &[(f64, u64, u64)]) -> Vec<TimeLeft> {
    let readings = check_end(trace);
    let first = readings.iter().position(|reading| reading.seconds.is_some()).expect("a trace becomes known");
    let running = &readings[first..readings.len() - 1];
    let fifth = running.len() / 5;
    let early = largest_step(&running[..=fifth]);
    let late = largest_step(&running[running.len() - 1 - fifth..]);
    assert!(early >= late, "steps grew: first fifth {early}, last fifth {late}: {readings:?}");
    readings
}

/// Checks only that the time before the end is right.
fn check_end(trace: &[(f64, u64, u64)]) -> Vec<TimeLeft> {
    let readings = readings(trace);
    let near = trace.len() - 2;
    let truth = (trace[near + 1].0 - trace[near].0).ceil() as u64;
    let left = readings[near].seconds.expect("near the end the estimate is known");
    let tolerance = (truth / 4).max(2);
    assert!(left.abs_diff(truth) <= tolerance, "near end {left}, truth {truth}, tolerance {tolerance}");
    readings
}

#[test]
fn a_steady_job_settles_and_ends_close_to_the_truth() {
    let trace = [
        (0.0, 0, 1000),
        (1.0, 50, 1000),
        (2.0, 100, 1000),
        (3.0, 150, 1000),
        (4.0, 200, 1000),
        (5.0, 250, 1000),
        (6.0, 300, 1000),
        (7.0, 350, 1000),
        (8.0, 400, 1000),
        (9.0, 450, 1000),
        (10.0, 500, 1000),
        (11.0, 550, 1000),
        (12.0, 600, 1000),
        (13.0, 650, 1000),
        (14.0, 700, 1000),
        (15.0, 750, 1000),
        (16.0, 800, 1000),
        (17.0, 850, 1000),
        (18.0, 900, 1000),
        (19.0, 950, 1000),
        (20.0, 1000, 1000),
    ];
    check_trace(&trace);
}

#[test]
fn a_slow_start_that_speeds_up_settles_and_ends_close_to_the_truth() {
    let trace = [
        (0.0, 0, 2000),
        (1.0, 10, 2000),
        (2.0, 20, 2000),
        (3.0, 30, 2000),
        (4.0, 40, 2000),
        (5.0, 50, 2000),
        (6.0, 80, 2000),
        (7.0, 110, 2000),
        (8.0, 140, 2000),
        (9.0, 170, 2000),
        (10.0, 200, 2000),
        (11.0, 260, 2000),
        (12.0, 320, 2000),
        (13.0, 380, 2000),
        (14.0, 440, 2000),
        (15.0, 500, 2000),
        (16.0, 600, 2000),
        (17.0, 700, 2000),
        (18.0, 800, 2000),
        (19.0, 900, 2000),
        (20.0, 1000, 2000),
        (21.0, 1100, 2000),
        (22.0, 1200, 2000),
        (23.0, 1300, 2000),
        (24.0, 1400, 2000),
        (25.0, 1500, 2000),
        (26.0, 1600, 2000),
        (27.0, 1700, 2000),
        (28.0, 1800, 2000),
        (29.0, 1900, 2000),
        (30.0, 2000, 2000),
    ];
    let readings = check_end(&trace);
    assert_eq!(readings[1].seconds, Some(199));
    assert!(readings[1].seconds.unwrap() > readings[2].seconds.unwrap());
}

#[test]
fn a_fast_start_that_slows_down_settles_and_ends_close_to_the_truth() {
    let trace = [
        (0.0, 0, 1000),
        (1.0, 100, 1000),
        (2.0, 200, 1000),
        (3.0, 300, 1000),
        (4.0, 400, 1000),
        (5.0, 500, 1000),
        (6.0, 560, 1000),
        (7.0, 620, 1000),
        (8.0, 680, 1000),
        (9.0, 740, 1000),
        (10.0, 800, 1000),
        (11.0, 830, 1000),
        (12.0, 860, 1000),
        (13.0, 890, 1000),
        (14.0, 920, 1000),
        (15.0, 950, 1000),
        (16.0, 960, 1000),
        (17.0, 970, 1000),
        (18.0, 980, 1000),
        (19.0, 990, 1000),
        (20.0, 1000, 1000),
    ];
    check_end(&trace);
}

#[test]
fn many_small_files_then_a_large_one_settle_and_end_close_to_the_truth() {
    let trace = [
        (0.0, 0, 10_000),
        (1.0, 100, 10_000),
        (2.0, 200, 10_000),
        (3.0, 300, 10_000),
        (4.0, 400, 10_000),
        (5.0, 500, 10_000),
        (6.0, 600, 10_000),
        (7.0, 700, 10_000),
        (8.0, 800, 10_000),
        (9.0, 900, 10_000),
        (10.0, 1500, 10_000),
        (11.0, 2500, 10_000),
        (12.0, 3500, 10_000),
        (13.0, 4500, 10_000),
        (14.0, 5500, 10_000),
        (15.0, 6500, 10_000),
        (16.0, 7500, 10_000),
        (17.0, 8500, 10_000),
        (18.0, 9000, 10_000),
        (19.0, 9500, 10_000),
        (20.0, 10_000, 10_000),
    ];
    check_end(&trace);
}

#[test]
fn a_half_minute_stall_is_named_and_then_the_estimate_recovers() {
    let trace = [
        (0.0, 0, 1500),
        (1.0, 50, 1500),
        (2.0, 100, 1500),
        (3.0, 150, 1500),
        (4.0, 200, 1500),
        (5.0, 250, 1500),
        (6.0, 300, 1500),
        (7.0, 350, 1500),
        (8.0, 400, 1500),
        (9.0, 450, 1500),
        (10.0, 500, 1500),
        (15.0, 500, 1500),
        (40.0, 500, 1500),
        (41.0, 550, 1500),
        (42.0, 600, 1500),
        (43.0, 650, 1500),
        (44.0, 700, 1500),
        (45.0, 750, 1500),
        (46.0, 800, 1500),
        (47.0, 850, 1500),
        (48.0, 900, 1500),
        (49.0, 950, 1500),
        (50.0, 1000, 1500),
        (51.0, 1050, 1500),
        (52.0, 1100, 1500),
        (53.0, 1150, 1500),
        (54.0, 1200, 1500),
        (55.0, 1250, 1500),
        (56.0, 1300, 1500),
        (57.0, 1350, 1500),
        (58.0, 1400, 1500),
        (59.0, 1450, 1500),
        (60.0, 1500, 1500),
    ];
    let readings = check_trace(&trace);
    assert_eq!(readings[11], TimeLeft { seconds: Some(20), is_stalled: false });
    assert_eq!(readings[12], TimeLeft { seconds: None, is_stalled: true });
    assert_eq!(readings[13], TimeLeft { seconds: Some(19), is_stalled: false });
}

#[test]
fn an_unknown_total_starts_without_an_estimate_and_then_settles() {
    let trace = [
        (0.0, 0, 0),
        (1.0, 50, 0),
        (2.0, 100, 0),
        (3.0, 150, 1000),
        (4.0, 200, 1000),
        (5.0, 250, 1000),
        (6.0, 300, 1000),
        (7.0, 350, 1000),
        (8.0, 400, 1000),
        (9.0, 450, 1000),
        (10.0, 500, 1000),
        (11.0, 550, 1000),
        (12.0, 600, 1000),
        (13.0, 650, 1000),
        (14.0, 700, 1000),
        (15.0, 750, 1000),
        (16.0, 800, 1000),
        (17.0, 850, 1000),
        (18.0, 900, 1000),
        (19.0, 950, 1000),
        (20.0, 1000, 1000),
    ];
    let readings = check_trace(&trace);
    assert!(readings[..3].iter().all(|reading| reading.seconds.is_none()));
    assert_eq!(readings[3].seconds, Some(17));
}

#[test]
fn a_two_second_job_converges_within_display_rounding() {
    let trace = [
        (0.0, 0, 1000),
        (0.1, 50, 1000),
        (0.2, 100, 1000),
        (0.3, 150, 1000),
        (0.4, 200, 1000),
        (0.5, 250, 1000),
        (0.6, 300, 1000),
        (0.7, 350, 1000),
        (0.8, 400, 1000),
        (0.9, 450, 1000),
        (1.0, 500, 1000),
        (1.1, 550, 1000),
        (1.2, 600, 1000),
        (1.3, 650, 1000),
        (1.4, 700, 1000),
        (1.5, 750, 1000),
        (1.6, 800, 1000),
        (1.7, 850, 1000),
        (1.8, 900, 1000),
        (1.9, 950, 1000),
        (2.0, 1000, 1000),
    ];
    let readings = readings(&trace);
    let fifth = trace.len() / 5;
    let early = largest_step(&readings[..=fifth]);
    let late = largest_step(&readings[readings.len() - 1 - fifth..]);
    assert!(early >= late.saturating_sub(1), "rounding hid settling: {early} then {late}");
    assert_eq!(readings[trace.len() - 2].seconds, Some(1));
    assert_eq!(readings[trace.len() - 1].seconds, Some(0));
}

#[test]
fn a_two_hour_job_settles_and_ends_close_to_the_truth() {
    let trace = [
        (0.0, 0, 7200),
        (360.0, 360, 7200),
        (720.0, 720, 7200),
        (1080.0, 1080, 7200),
        (1440.0, 1440, 7200),
        (1800.0, 1800, 7200),
        (2160.0, 2160, 7200),
        (2520.0, 2520, 7200),
        (2880.0, 2880, 7200),
        (3240.0, 3240, 7200),
        (3600.0, 3600, 7200),
        (3960.0, 3960, 7200),
        (4320.0, 4320, 7200),
        (4680.0, 4680, 7200),
        (5040.0, 5040, 7200),
        (5400.0, 5400, 7200),
        (5760.0, 5760, 7200),
        (6120.0, 6120, 7200),
        (6480.0, 6480, 7200),
        (6840.0, 6840, 7200),
        (7200.0, 7200, 7200),
    ];
    check_trace(&trace);
}

#[test]
fn a_resumed_upload_waits_for_new_progress() {
    let mut eta = Eta::default();
    let mut at =
        |elapsed, done| eta.update(Progress { elapsed: Duration::from_secs(elapsed), done, total: 1000, base: 400 });
    assert_eq!(at(0, 400).seconds, None);
    assert_eq!(at(4, 600).seconds, Some(8));
}

#[test]
fn read_frequency_does_not_change_the_estimate() {
    const PIECE: u64 = 64 * 1024;
    let mut millis = 0;
    let pieces: Vec<(Duration, u64)> = (0..1200)
        .map(|index| {
            millis += 40 + ((index * 37) % 5) * 25;
            (Duration::from_millis(millis), (index + 1) * PIECE)
        })
        .collect();
    let total = pieces.last().unwrap().1;
    let read = |per_second: u64| {
        let mut eta = Eta::default();
        let seconds = pieces.last().unwrap().0.as_secs() + 2;
        (0..=seconds * per_second)
            .filter_map(|frame| {
                let elapsed = Duration::from_secs_f64(frame as f64 / per_second as f64);
                let done = pieces.iter().take_while(|(at, _)| *at <= elapsed).last().map_or(0, |(_, done)| *done);
                let left = eta.update(Progress { elapsed, done, total, base: 0 });
                (frame % per_second == 0 && frame / per_second >= 5).then_some(left.seconds)
            })
            .collect::<Vec<_>>()
    };
    let sixty = read(60);
    let four = read(4);
    let one = read(1);
    assert!(!one.is_empty() && sixty.len() == one.len() && four.len() == one.len());
    for (at, ((sixty, four), one)) in sixty.iter().zip(&four).zip(&one).enumerate() {
        let (sixty, four, one) = (sixty.unwrap(), four.unwrap(), one.unwrap());
        let tolerance = (one / 10).max(2);
        assert!(sixty.abs_diff(one) <= tolerance, "60 Hz {sixty}, 1 Hz {one} at {} s", at + 5);
        assert!(four.abs_diff(one) <= tolerance, "4 Hz {four}, 1 Hz {one} at {} s", at + 5);
    }
}

#[test]
fn a_late_dip_moves_little_and_a_lasting_slowdown_is_followed() {
    const RATE: u64 = 64 * 1024;
    const TOTAL: u64 = 300 * RATE;
    let mut dip = Eta::default();
    let mut before = 0;
    let mut during = 0;
    for second in 1..=152 {
        let done = match second {
            0..=150 => second * RATE,
            151 => 150 * RATE + RATE / 2,
            _ => 151 * RATE + RATE / 2,
        };
        let left = dip.update(Progress { elapsed: Duration::from_secs(second), done, total: TOTAL, base: 0 });
        if second == 150 {
            before = left.seconds.unwrap();
        }
        if second == 151 {
            during = left.seconds.unwrap();
        }
    }
    assert!(during.abs_diff(before) < before * 15 / 100, "before {before}, dip {during}");

    let mut lasting = Eta::default();
    let mut left = 0;
    for second in 1..=211 {
        let done = if second <= 150 { second * RATE } else { 150 * RATE + (second - 150) * RATE / 2 };
        left = lasting
            .update(Progress { elapsed: Duration::from_secs(second), done, total: TOTAL, base: 0 })
            .seconds
            .unwrap();
    }
    let done = 150 * RATE + 61 * RATE / 2;
    let truth = (TOTAL - done) / (RATE / 2);
    assert!(left.abs_diff(truth) <= truth / 5, "estimate {left}, truth {truth}");
}

#[test]
fn an_unread_minute_uses_the_whole_gap_without_a_second_jump() {
    const RATE: u64 = 64 * 1024;
    const TOTAL: u64 = 1200 * RATE;
    let mut eta = Eta::default();
    for second in 1..=60 {
        eta.update(Progress { elapsed: Duration::from_secs(second), done: second * RATE, total: TOTAL, base: 0 });
    }
    let first = eta
        .update(Progress { elapsed: Duration::from_secs(120), done: 300 * RATE, total: TOTAL, base: 0 })
        .seconds
        .unwrap();
    let truth = 225;
    assert!(first.abs_diff(truth) <= truth / 4, "after gap {first}, truth {truth}");
    let second = eta
        .update(Progress { elapsed: Duration::from_secs(121), done: 304 * RATE, total: TOTAL, base: 0 })
        .seconds
        .unwrap();
    assert!(second.abs_diff(truth - 1) <= (truth - 1) / 4, "next {second}, truth {}", truth - 1);
    assert!(second.abs_diff(first) <= (truth - 1) / 4, "step {first} to {second}");
}

/// Hundredths of a megabyte a second, of a steady download.
const UNEVEN: [u64; 73] = [
    154, 262, 170, 154, 168, 179, 157, 156, 197, 302, 185, 312, 179, 180, 281, 167, 162, 147, 150, 109, 105, 164, 158,
    130, 152, 122, 169, 314, 176, 169, 169, 167, 190, 167, 111, 177, 162, 170, 172, 214, 183, 180, 199, 159, 167, 151,
    150, 167, 176, 128, 59, 153, 87, 184, 143, 162, 173, 153, 147, 106, 195, 159, 189, 172, 157, 159, 189, 151, 94,
    160, 175, 162, 137,
];

/// Each second's time left, and the truth, at `speed`.
fn uneven(seconds: usize, speed: impl Fn(usize, u64) -> u64) -> Vec<(u64, u64)> {
    let steps: Vec<u64> = (0..seconds).map(|at| speed(at, UNEVEN[at % UNEVEN.len()] * 10_000)).collect();
    let (total, mut eta, mut done) = (steps.iter().sum(), Eta::default(), 0);
    let read = |(at, step): (usize, &u64)| {
        done += step;
        let elapsed = Duration::from_secs(at as u64 + 1);
        let left = eta.update(Progress { elapsed, done, total, base: 0 });
        (left.seconds.unwrap(), (seconds - at - 1) as u64)
    };
    steps.iter().enumerate().map(read).collect()
}

/// When the time left did more than count down.
fn jumps(shown: &[(u64, u64)]) -> Vec<usize> {
    let is_jump = |pair: &[(u64, u64)]| !(pair[0].0.saturating_sub(2)..=pair[0].0).contains(&pair[1].0);
    shown.windows(2).enumerate().filter(|(_, pair)| is_jump(pair)).map(|(at, _)| at + 1).collect()
}

#[test]
fn an_uneven_but_steady_speed_only_counts_down() {
    let shown = uneven(440, |_, speed| speed);
    assert!(jumps(&shown).iter().all(|at| *at < 10), "{:?}", jumps(&shown));
    for (at, (left, truth)) in shown.iter().enumerate().skip(30) {
        assert!(left.abs_diff(*truth) <= 3 + truth / 10, "at {at}: {left}, truth {truth}");
    }
}

#[test]
fn a_lasting_change_of_speed_moves_the_time_soon_and_seldom() {
    for (times, over) in [(1, 3), (3, 1)] {
        let shown = uneven(440, |at, speed| if at < 200 { speed } else { speed * times / over });
        let late: Vec<usize> = jumps(&shown).into_iter().filter(|at| *at >= 10).collect();
        assert!((205..=215).contains(&late[0]) && late.len() <= 2 && late[late.len() - 1] < 240, "{late:?}");
        for (at, (left, truth)) in shown.iter().enumerate().skip(240) {
            assert!(left.abs_diff(*truth) <= 3 + truth / 6, "at {at}: {left}, truth {truth}");
        }
    }
}

#[test]
fn a_dip_of_four_seconds_moves_nothing() {
    let shown = uneven(440, |at, speed| if (200..204).contains(&at) { speed / 10 } else { speed });
    assert!(jumps(&shown).iter().all(|at| *at < 10), "{:?}", jumps(&shown));
}
