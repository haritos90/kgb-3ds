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
