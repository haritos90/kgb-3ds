use super::*;

type Step = fn(&Backlight, &mut dyn FnMut(bool) -> Answer);

/// The calls `step` makes, each ending in `answer`.
fn calls(light: &Backlight, step: Step, answer: Answer) -> Vec<bool> {
    let mut calls = Vec::new();
    step(light, &mut |is_on| {
        calls.push(is_on);
        answer
    });
    calls
}

const SEND: Step = |light, call| light.send(call);
const COVER: Step = |light, call| light.cover(call);
const UNCOVER: Step = |light, call| light.uncover(call);
const CLEAR: Step = |light, call| light.clear(call);

#[test]
fn home_finds_dark_screens_lit_and_leaves_them_dark() {
    let light = Backlight::lit();
    assert!(calls(&light, COVER, Ok(())).is_empty() && calls(&light, UNCOVER, Ok(())).is_empty());
    light.order(false);
    assert_eq!(calls(&light, SEND, Ok(())), [false]);
    assert_eq!(calls(&light, COVER, Ok(())), [true]);
    assert_eq!(calls(&light, UNCOVER, Ok(())), [false]);
    light.order(true);
    assert_eq!(calls(&light, SEND, Ok(())), [true]);
    assert!(calls(&light, COVER, Ok(())).is_empty());
}

#[test]
fn an_order_not_sent_yet_gives_way_to_home_and_holds_after() {
    let light = Backlight::lit();
    light.order(false);
    assert_eq!(calls(&light, COVER, Ok(())), [true]);
    assert!(calls(&light, SEND, Ok(())).is_empty(), "nothing darkens HOME");
    assert_eq!(calls(&light, UNCOVER, Ok(())), [false]);
}

#[test]
fn screens_that_did_not_go_dark_count_as_lit() {
    let light = Backlight::lit();
    light.order(false);
    assert_eq!(calls(&light, SEND, Err(-1)), [false]);
    assert_eq!((light.take_answer(), light.take_answer()), (Some(Err(-1)), None));
    assert!(calls(&light, COVER, Ok(())).is_empty() && calls(&light, UNCOVER, Ok(())).is_empty());
}

#[test]
fn the_exit_lights_dark_screens_once_and_sends_an_order_left_over() {
    let light = Backlight::lit();
    light.order(false);
    assert_eq!(calls(&light, SEND, Ok(())), [false]);
    assert_eq!(calls(&light, CLEAR, Ok(())), [true]);
    assert!(calls(&light, CLEAR, Ok(())).is_empty());
    light.order(false);
    light.order(true);
    assert_eq!(calls(&light, CLEAR, Ok(())), [true]);
}

#[test]
fn the_exit_asks_again_after_a_refused_light() {
    let light = Backlight::lit();
    light.order(false);
    assert_eq!(calls(&light, SEND, Ok(())), [false]);
    light.order(true);
    assert_eq!(calls(&light, SEND, Err(-1)), [true]);
    assert_eq!(calls(&light, CLEAR, Err(-1)), [true]);
    assert_eq!(calls(&light, CLEAR, Ok(())), [true]);
    assert!(calls(&light, CLEAR, Ok(())).is_empty());
}
