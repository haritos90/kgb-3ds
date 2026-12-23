use super::*;

#[test]
fn the_apps_date_is_never_before_its_lists() {
    assert!(built() >= super::super::listed());
}

#[test]
fn the_commit_time_is_digits_alone() {
    assert_eq!(seconds("1794873357"), 1_794_873_357);
    for wrong in ["", " 1794873357", "1794873357\n", "-5", "17948x", "99999999999999999999"] {
        assert!(std::panic::catch_unwind(|| seconds(wrong)).is_err(), "{wrong:?}");
    }
}

#[test]
fn the_floor_only_moves_forward() {
    let floor = Floor::new();
    assert_eq!(floor.now(), built());
    let later = built() + 100;
    floor.lift(built() - 1, later);
    assert_eq!(floor.now(), built());
    for (signed, now) in [(9, 9), (5, 9), (0, 9), (10, 10)] {
        floor.lift(built() + signed, later);
        assert_eq!(floor.now(), built() + now);
    }
}

#[test]
fn a_time_signed_ahead_moves_the_floor_to_the_later_of_clock_and_build() {
    let ahead = u64::from(u32::MAX);
    for (now, then) in [(0, built()), (built() - 1, built()), (built() + 5, built() + 5)] {
        let floor = Floor::new();
        floor.lift(ahead, now);
        assert_eq!(floor.now(), then, "{now}");
        // What the clock said earlier stays reached.
        floor.lift(ahead, 0);
        assert_eq!(floor.now(), then, "{now}");
    }
}
