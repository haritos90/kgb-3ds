use std::sync::mpsc::channel;
use std::thread;

use super::*;

const REFUSED: Answer = Err(-7);

/// Sends what is due; the value of each call.
fn sent<T: Copy + PartialEq>(relay: &Relay<T>, answer: Answer) -> Vec<T> {
    let mut sent = Vec::new();
    relay.send(|value| {
        sent.push(value);
        answer
    });
    sent
}

#[test]
fn only_the_newest_wish_is_sent_and_a_repeat_only_when_asked() {
    let relay = Relay::new(0);
    assert!(!relay.want(0));
    assert!(relay.want(1) && relay.want(2));
    assert_eq!(sent(&relay, Ok(())), [2]);
    assert!(!relay.want(2));
    assert!(sent(&relay, Ok(())).is_empty());
    relay.want_again(2);
    assert_eq!(sent(&relay, Ok(())), [2]);
    // Wanted and taken back before a call.
    assert!(relay.want(3) && !relay.want(2));
    assert!(sent(&relay, Ok(())).is_empty());
}

#[test]
fn a_refusal_is_told_once_and_the_wish_may_be_made_again() {
    let relay = Relay::new(false);
    relay.want(true);
    assert_eq!(relay.take_answer(), None);
    assert_eq!(sent(&relay, REFUSED), [true]);
    assert_eq!((relay.sent(), relay.take_answer(), relay.take_answer()), (false, Some(REFUSED), None));
    assert!(relay.want(true));
    assert_eq!(sent(&relay, Ok(())), [true]);
    assert_eq!((relay.sent(), relay.take_answer()), (true, Some(Ok(()))));
}

#[test]
fn a_wish_during_a_call_is_sent_by_the_thread_in_it() {
    let relay = Relay::new(0);
    relay.want(1);
    let mut order = Vec::new();
    relay.send(|value| {
        order.push(value);
        if value == 1 {
            relay.want(2);
            // Another thread finds the call at work, and goes on.
            assert!(sent(&relay, Ok(())).is_empty());
        }
        if value == 1 { REFUSED } else { Ok(()) }
    });
    assert_eq!(order, [1, 2]);
    // The first call's refusal does not answer the second wish.
    assert_eq!((relay.sent(), relay.take_answer()), (2, Some(Ok(()))));
}

#[test]
fn nothing_is_wanted_after_the_last_wish() {
    let relay = Relay::new(false);
    relay.want(true);
    assert_eq!(sent(&relay, Ok(())), [true]);
    relay.settle(false);
    // Due still, whoever wants something else meanwhile.
    assert!(relay.want(true));
    assert_eq!(sent(&relay, Ok(())), [false]);
    assert!(!relay.want(true));
    relay.settle(false);
    assert!(sent(&relay, Ok(())).is_empty() && !relay.sent());
    // Made while another thread's call runs, it is the last.
    let (relay, mut order) = (Relay::new(false), Vec::new());
    relay.want(true);
    relay.send(|value| {
        order.push(value);
        relay.settle(false);
        relay.want(true);
        Ok(())
    });
    assert_eq!(order, [true, false]);
}

#[test]
#[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
fn nobody_waits_for_a_call_that_hangs() {
    let relay = Relay::new(0);
    let ((began, has_begun), (let_go, goes_on)) = (channel(), channel::<()>());
    relay.want(1);
    thread::scope(|scope| {
        let relay = &relay;
        scope.spawn(move || {
            relay.send(|value| {
                began.send(value).unwrap();
                // Ends early only if this test failed.
                goes_on.recv().ok();
                Ok(())
            });
        });
        assert_eq!(has_begun.recv(), Ok(1));
        assert!(relay.want(2));
        assert!(sent(relay, Ok(())).is_empty());
        assert_eq!(relay.take_answer(), None);
        let_go.send(()).unwrap();
        assert_eq!(has_begun.recv(), Ok(2));
        drop(let_go);
    });
    assert_eq!((relay.sent(), relay.take_answer()), (2, Some(Ok(()))));
}
