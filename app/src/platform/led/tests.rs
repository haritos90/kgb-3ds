use super::*;

/// The frames a colour is not dark in.
fn lit(frames: [u8; FRAMES]) -> Vec<usize> {
    (0..FRAMES).filter(|at| frames[*at] != 0).collect()
}

#[test]
fn off_is_dark_in_every_frame_and_holds() {
    let bytes = Pattern::OFF.bytes();
    assert_eq!(bytes[..4], [38, 0, 0xFF, 0]);
    assert!(bytes[4..].iter().all(|byte| *byte == 0));
}

#[test]
fn done_blinks_green_twice() {
    let done = Pattern::of(Glow::Done);
    assert_eq!(lit(done.green), [1, 2, 3, 4, 9, 10, 11, 12]);
    assert!(lit(done.red).is_empty() && lit(done.blue).is_empty());
    assert!(done.green.iter().all(|level| *level == 0 || *level == 0xFF));
}

#[test]
fn failed_blinks_amber_three_times() {
    let failed = Pattern::of(Glow::Failed);
    let frames = [1, 2, 3, 4, 9, 10, 11, 12, 17, 18, 19, 20];
    assert_eq!((lit(failed.red), lit(failed.green)), (frames.to_vec(), frames.to_vec()));
    assert!(lit(failed.blue).is_empty());
    // Not red alone, which HOME reads as a low battery.
    assert_eq!((failed.red[1], failed.green[1]), (0xFF, 0x50));
}

#[test]
fn asks_blinks_blue_once() {
    let asks = Pattern::of(Glow::Asks);
    assert_eq!(lit(asks.blue), [1, 2, 3, 4]);
    assert!(lit(asks.red).is_empty() && lit(asks.green).is_empty());
}

#[test]
fn every_round_starts_and_ends_dark() {
    for glow in [Glow::Asks, Glow::Done, Glow::Failed] {
        let pattern = Pattern::of(glow);
        for colour in [pattern.red, pattern.green, pattern.blue] {
            assert_eq!((colour[0], colour[FRAMES - 1]), (0, 0), "{glow:?}");
        }
        // The pause between rounds is the dark last frame, repeated.
        assert_eq!((pattern.ticks, pattern.fade, pattern.repeats), (38, 0, 32));
    }
}

#[test]
fn the_bytes_are_the_chips_header_then_red_green_blue() {
    let failed = Pattern::of(Glow::Failed);
    let bytes = failed.bytes();
    assert_eq!(bytes.len(), 100);
    assert_eq!(bytes[..4], [38, 0, 32, 0]);
    assert_eq!(bytes[4..36], failed.red);
    assert_eq!(bytes[36..68], failed.green);
    assert_eq!(bytes[68..], failed.blue);
}

#[test]
fn only_the_dark_pattern_holds_its_last_frame() {
    assert_eq!(Pattern::OFF.repeats, 0xFF);
    assert!([Glow::Done, Glow::Failed].iter().all(|glow| Pattern::of(*glow).repeats != 0xFF));
    assert_ne!(Pattern::of(Glow::Done), Pattern::of(Glow::Failed));
    assert!([Glow::Done, Glow::Failed].iter().all(|glow| Pattern::of(*glow) != Pattern::OFF));
}

/// One worker pass: what it sent, whether it failed.
fn followed(led: &Led, is_broken: bool) -> (Option<Pattern>, bool) {
    let mut sent = None;
    let failed = led.follow(|pattern| {
        sent = Some(*pattern);
        if is_broken { Err(io::ErrorKind::Unsupported.into()) } else { Ok(()) }
    });
    (sent, failed.is_some())
}

#[test]
fn the_worker_sends_a_pattern_only_when_it_changed() {
    let (led, done) = (Led::dark(), Pattern::of(Glow::Done));
    assert_eq!(followed(&led, false), (None, false), "dark from the start");
    led.want(&done);
    assert_eq!(followed(&led, false), (Some(done), false));
    led.want(&done);
    assert_eq!(followed(&led, false), (None, false));
    led.want(&Pattern::OFF);
    assert_eq!(followed(&led, false), (Some(Pattern::OFF), false));
    // Lit and out between looks: nothing to send.
    led.want(&done);
    led.want(&Pattern::OFF);
    assert_eq!(followed(&led, false), (None, false));
}

#[test]
fn a_failed_call_is_told_once_and_never_tried_again() {
    let led = Led::dark();
    led.want(&Pattern::of(Glow::Done));
    assert_eq!(followed(&led, true), (Some(Pattern::of(Glow::Done)), true));
    led.want(&Pattern::of(Glow::Failed));
    assert_eq!(followed(&led, false), (None, false));
}

#[test]
fn clearing_puts_a_lit_led_out_and_a_late_worker_lights_nothing() {
    let led = Led::dark();
    let mut sent = Vec::new();
    let mut send = |pattern: &Pattern| {
        sent.push(*pattern);
        Ok(())
    };
    led.clear(&mut send);
    led.want(&Pattern::of(Glow::Done));
    led.follow(&mut send);
    // Wanted, but not sent when the app closes.
    led.want(&Pattern::of(Glow::Failed));
    led.clear(&mut send);
    led.follow(&mut send);
    assert_eq!(sent, [Pattern::of(Glow::Done), Pattern::OFF]);
}
