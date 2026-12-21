use super::*;

const DAY: u64 = 86_400;

#[test]
fn the_floor_starts_at_the_apps_own_date() {
    assert_eq!(Floor::new().now(), built());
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
    floor.lift(built() + 9 * DAY);
    floor.lift(built() + DAY);
    floor.lift(5);
    assert_eq!(floor.now(), built() + 9 * DAY);
    let early = Floor::new();
    early.lift(built() - DAY);
    assert_eq!(early.now(), built());
}
