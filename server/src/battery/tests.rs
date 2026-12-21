use super::*;

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn millis(n: u64) -> Duration {
    Duration::from_millis(n)
}

fn on_battery(at: Duration, level: u8) -> Reading {
    Reading { at, level, is_charging: false }
}

/// Level of a drain losing a point each `every` seconds.
fn draining(from: u8, first: u64, every: u64) -> impl Fn(u64) -> u8 {
    move |at| from - ((at + every - first) / every) as u8
}

/// Feeds a reading a second, checking each rate.
fn run(tracker: &mut Tracker, (from, to): (u64, u64), level: &dyn Fn(u64) -> u8, expect: &dyn Fn(u64) -> Use) {
    for at in from..=to {
        tracker.note(on_battery(secs(at), level(at)));
        assert_eq!(tracker.rate(secs(at)), expect(at), "at {at} s");
    }
}

/// Readings a second; each level holds to the next.
fn follow(tracker: &mut Tracker, path: &[(u64, u8)]) {
    for pair in path.windows(2) {
        let [(from, level), (to, _)] = pair else { continue };
        (*from..*to).for_each(|at| tracker.note(on_battery(secs(at), *level)));
    }
    if let Some((at, level)) = path.last() {
        tracker.note(on_battery(secs(*at), *level));
    }
}

fn figure(per_hour: u32, minutes: u32, tenths_of_watts: u32) -> Use {
    Use::Figure(Figure { per_hour, minutes, tenths_of_watts })
}

#[test]
fn a_steady_drain_shows_its_first_figure_at_the_fourth_drop() {
    // Drops at 100, 250, 400, 550 s: 24 %/h.
    let level = draining(80, 100, 150);
    let mut tracker = Tracker::default();
    assert_eq!(tracker.rate(secs(0)), Use::Unread);
    run(&mut tracker, (0, 549), &level, &|_| Use::Measuring);
    run(&mut tracker, (550, 699), &level, &|_| figure(24, 8, 12));
    // The fifth drop keeps the pace and lengthens the window.
    run(&mut tracker, (700, 700), &level, &|_| figure(24, 10, 12));
}

#[test]
fn a_figure_is_timed_from_the_first_drop_to_the_last_not_from_two_readings() {
    // Drops every minute after the first: 60 %/h.
    let mut tracker = Tracker::default();
    follow(&mut tracker, &[(0, 90), (10, 89), (70, 88), (130, 87), (190, 86)]);
    assert_eq!(tracker.rate(secs(190)), figure(60, 3, 29));
}

#[test]
fn a_slow_drain_is_under_after_half_an_hour_and_never_shows_a_figure() {
    // Drops at 100, 1000, 1900, 2800, 3700 s: 4 %/h.
    let level = draining(80, 100, 900);
    let mut tracker = Tracker::default();
    run(&mut tracker, (0, 1899), &level, &|_| Use::Measuring);
    run(&mut tracker, (1900, 3800), &level, &|_| Use::Under);
    assert_eq!(UNDER_PER_HOUR, 6);
}

#[test]
fn six_percent_an_hour_is_the_slowest_figure() {
    // Drops at 100, 700, 1300, 1900 s: exactly 6 %/h.
    let level = draining(80, 100, 600);
    let mut tracker = Tracker::default();
    run(&mut tracker, (0, 1899), &level, &|_| Use::Measuring);
    run(&mut tracker, (1900, 1900), &level, &|_| figure(6, 30, 3));
}

#[test]
fn a_charger_in_or_out_starts_over() {
    let mut tracker = Tracker::default();
    // Two drops, then the charger comes in.
    run(&mut tracker, (0, 300), &draining(80, 50, 100), &|_| Use::Measuring);
    for at in 301..=400 {
        tracker.note(Reading { at: secs(at), level: 77, is_charging: true });
        assert_eq!(tracker.rate(secs(at)), Use::Charging);
    }
    // Out again: the earlier drops do not count.
    let level = |at: u64| 90 - ((at - 400) / 100) as u8;
    run(&mut tracker, (401, 799), &level, &|_| Use::Measuring);
    run(&mut tracker, (800, 800), &level, &|_| figure(36, 5, 17));
}

#[test]
fn drops_while_charging_are_not_timed() {
    let mut tracker = Tracker::default();
    for (at, level) in [(0, 90), (1, 89), (2, 88), (3, 87), (4, 86), (5, 85)] {
        tracker.note(Reading { at: secs(at), level, is_charging: true });
    }
    assert_eq!(tracker.rate(secs(5)), Use::Charging);
    tracker.note(on_battery(secs(6), 85));
    assert_eq!(tracker.rate(secs(6)), Use::Measuring);
}

#[test]
fn a_level_that_rises_starts_over() {
    let mut tracker = Tracker::default();
    // A rise at 250 forgets the drops at 100, 200.
    follow(&mut tracker, &[(0, 80), (100, 79), (200, 78), (250, 79)]);
    assert_eq!(tracker.rate(secs(250)), Use::Measuring);
    // New drops at 300, 400, 500 and 600 s.
    follow(&mut tracker, &[(251, 79), (300, 78), (400, 77), (500, 76)]);
    assert_eq!(tracker.rate(secs(500)), Use::Measuring);
    follow(&mut tracker, &[(501, 76), (600, 75)]);
    assert_eq!(tracker.rate(secs(600)), figure(36, 5, 17));
}

#[test]
fn readings_that_stop_for_longer_than_the_gap_start_over() {
    let mut tracker = Tracker::default();
    follow(&mut tracker, &[(0, 80), (100, 79), (200, 78), (300, 77), (400, 76)]);
    assert_eq!(tracker.rate(secs(400)), figure(36, 5, 17));
    // Exactly the gap is no break.
    tracker.note(on_battery(secs(400) + SAMPLES_STALE, 76));
    assert_eq!(tracker.rate(secs(400) + SAMPLES_STALE), figure(36, 5, 17));
    // A little more than the gap: the series is gone.
    let later = secs(400) + SAMPLES_STALE * 2 + millis(1);
    tracker.note(on_battery(later, 75));
    assert_eq!(tracker.rate(later), Use::Measuring);
}

#[test]
fn a_reading_that_is_old_is_unread() {
    let mut tracker = Tracker::default();
    tracker.note(on_battery(secs(10), 80));
    assert_eq!(tracker.rate(secs(10) + SAMPLES_STALE), Use::Measuring);
    assert_eq!(tracker.rate(secs(10) + SAMPLES_STALE + millis(1)), Use::Unread);
    // Before the newest reading means the clock moved back.
    assert_eq!(tracker.rate(secs(9)), Use::Unread);
}

#[test]
fn a_clock_that_jumps_backwards_starts_over() {
    let mut tracker = Tracker::default();
    follow(&mut tracker, &[(1000, 80), (1100, 79), (1200, 78), (1300, 77), (1400, 76)]);
    assert_eq!(tracker.rate(secs(1400)), figure(36, 5, 17));
    tracker.note(on_battery(secs(500), 76));
    assert_eq!(tracker.rate(secs(500)), Use::Measuring);
    // The next first drop is timed by the new clock.
    follow(&mut tracker, &[(501, 76), (600, 75), (700, 74), (800, 73), (900, 72)]);
    assert_eq!(tracker.rate(secs(900)), figure(36, 5, 17));
}

#[test]
fn a_fall_of_several_points_counts_each_of_them() {
    let mut tracker = Tracker::default();
    // One point, then two at once, then one.
    follow(&mut tracker, &[(0, 50), (100, 49), (200, 47), (300, 46)]);
    assert_eq!(tracker.rate(secs(300)), figure(54, 3, 26));
}

#[test]
fn the_first_readings_are_measuring() {
    let mut tracker = Tracker::default();
    tracker.note(on_battery(secs(5), 80));
    assert_eq!(tracker.rate(secs(5)), Use::Measuring);
    tracker.note(on_battery(secs(6), 80));
    assert_eq!(tracker.rate(secs(6)), Use::Measuring);
}

#[test]
fn the_words_of_the_api() {
    let words = [Use::Unread, Use::Charging, Use::Measuring, Use::Under, figure(24, 8, 12)].map(Use::as_str);
    assert_eq!(words, ["unread", "charging", "measuring", "under", "figure"]);
}

#[test]
fn capacity_follows_the_model_and_the_lowest_stands_in() {
    // CTR, SPR, KTR, FTR, RED, JAN.
    assert_eq!([0, 1, 2, 3, 4, 5].map(|code| capacity_mah(Some(code))), [1300, 1750, 1400, 1300, 1750, 1300]);
    assert_eq!([capacity_mah(Some(6)), capacity_mah(None)], [1300, 1300]);
}

#[test]
fn watts_come_from_the_rate_the_capacity_and_the_cell_voltage() {
    // 24 %/h of 1300 mAh at 3.7 V: 1.15 W.
    let watts = [(24.0, 1300), (24.0, 1750), (60.0, 1750), (10.0, 1400), (6.0, 1300), (0.0, 1300)];
    assert_eq!(watts.map(|(rate, mah)| tenths_of_watts(rate, mah)), [12, 16, 39, 5, 3, 0]);
}

#[test]
fn a_figure_carries_the_set_capacity() {
    let mut tracker = Tracker::default();
    tracker.set_capacity(capacity_mah(Some(1)));
    follow(&mut tracker, &[(0, 80), (100, 79), (200, 78), (300, 77), (400, 76)]);
    // 36 %/h of 1750 mAh at 3.7 V: 2.33 W.
    assert_eq!(tracker.rate(secs(400)), figure(36, 5, 23));
}
