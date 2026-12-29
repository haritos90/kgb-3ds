//! The thread library's bookkeeping, tried without a console.

#[path = "../../../vendor/pthread-3ds/src/cond.rs"]
mod cond;
mod crowds;
#[path = "../../../vendor/pthread-3ds/src/destructors.rs"]
mod destructors;
mod kernel;
mod shapes;
#[path = "../../../vendor/pthread-3ds/src/table.rs"]
mod table;

use std::cell::RefCell;
use std::ptr;

use cond::Moment;
use table::{PThread, Table, finished, get, insert, remove, started};

const ID: u32 = 7;
const KEY: u32 = 1;

/// A thread's values, by key.
type Values = RefCell<Vec<(u32, *mut u8)>>;

/// A value that is only told apart.
fn value(at: usize) -> *mut u8 {
    ptr::without_provenance_mut(at)
}

/// Ends a thread that holds `values`; gives what was destroyed.
fn destroyed(keys: &[(u32, Option<char>)], values: &Values, on: impl Fn(char)) -> Vec<(char, usize)> {
    let mut all = Vec::new();
    let take = |last| destructors::take(keys, &mut values.borrow_mut(), last);
    destructors::run(take, |destructor, value| {
        all.push((destructor, value.addr()));
        on(destructor);
    });
    all
}

#[test]
fn every_thread_that_ends_runs_the_destructor_of_a_shared_key() {
    let keys = [(KEY, Some('a'))];
    for at in [10, 20] {
        let values = RefCell::new(vec![(KEY, value(at))]);
        assert_eq!(destroyed(&keys, &values, |_| {}), [('a', at)]);
    }
}

#[test]
fn a_value_is_cleared_first_and_one_set_meanwhile_is_destroyed_too() {
    let keys = [(3, Some('c')), (1, Some('a')), (4, Some('d')), (2, None)];
    let values = RefCell::new(vec![(3, value(30)), (1, value(10)), (4, value(0)), (2, value(20))]);
    let sets_once = |destructor| {
        let mut values = values.borrow_mut();
        if destructor == 'c' {
            let at = |key| values.iter().find(|(found, _)| *found == key).unwrap().1;
            assert!(at(3).is_null() && !at(2).is_null());
            destructors::set(&mut values, 1, value(11));
        }
    };
    assert_eq!(destroyed(&keys, &values, sets_once), [('a', 10), ('c', 30), ('a', 11)]);
}

#[test]
fn a_destructor_that_always_sets_its_value_ends_after_four_rounds() {
    let keys = [(KEY, Some('a'))];
    let values = RefCell::new(vec![(KEY, value(10))]);
    let sets_again = |_| {
        destructors::set(&mut values.borrow_mut(), KEY, value(10));
    };
    assert_eq!(destroyed(&keys, &values, sets_again).len(), 4);
}

/// `PThread` as its thread, whether finished, and its result.
fn seen(threads: &Table<u32, char, u8>) -> Option<(char, bool, u8)> {
    get(threads, &ID).map(|thread| (thread.thread, thread.is_finished, thread.result))
}

#[test]
fn a_thread_done_before_it_is_entered_is_entered_as_finished() {
    let mut threads = Table::new();
    finished(&mut threads, ID, 5);
    started(&mut threads, ID, 't', 0);
    assert_eq!(seen(&threads), Some(('t', true, 5)));
}

#[test]
fn a_thread_stays_until_it_is_joined_and_goes_once_detached() {
    let mut threads = Table::new();
    started(&mut threads, ID, 't', 40);
    assert_eq!((seen(&threads), get(&threads, &ID).unwrap().os_thread_id), (Some(('t', false, 0)), 40));
    finished(&mut threads, ID, 5);
    assert_eq!(seen(&threads), Some(('t', true, 5)));
    started(&mut threads, ID + 1, 'u', 41);
    threads.iter_mut().find(|(id, _)| *id == ID + 1).unwrap().1.is_detached = true;
    finished(&mut threads, ID + 1, 5);
    assert!(get(&threads, &(ID + 1)).is_none());
    insert(&mut threads, ID, PThread { thread: 'm', os_thread_id: 9, ..PThread::default() });
    assert_eq!((threads.len(), get(&threads, &ID).unwrap().os_thread_id), (1, 9));
    assert_eq!(remove(&mut threads, &ID).unwrap().thread, 'm');
    assert!(threads.is_empty());
}

#[test]
fn the_time_left_ends_at_zero_and_never_overflows() {
    let at = |seconds, nanoseconds| Moment { seconds, nanoseconds };
    let now = at(1000, 500_000);
    assert_eq!([now.until(at(1000, 3_000_000)), now.until(at(1001, 0))], [2_500_000, 999_500_000]);
    let passed = [now, at(1000, 499_999), at(999, 999_999_999), at(0, 0), at(i64::MIN, 0)];
    assert_eq!(passed.map(|end| now.until(end)), [0; 5]);
    assert_eq!(now.until(at(i64::MAX, 999_999_999)), i64::MAX - 500_000);
}

#[test]
fn a_deadline_between_two_milliseconds_counts_as_past_at_the_first() {
    let at = |nanoseconds| Moment { seconds: 1000, nanoseconds };
    let end = at(2_500_000);
    let shown = [0, 1_000_000, 2_000_000, 3_000_000];
    assert_eq!(shown.map(|now| at(now).may_be_past(end)), [false, false, true, true]);
    // A whole millisecond left is one the clock shows.
    assert_eq!([at(1_500_000), at(1_500_001)].map(|now| now.may_be_past(end)), [false, true]);
}
