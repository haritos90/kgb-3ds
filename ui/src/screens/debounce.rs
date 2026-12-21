//! A briefly lost touch, held until a delay runs out.

use std::time::{Duration, Instant};

use super::press::Point;

/// The finger as a press follows it this frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Finger {
    At(Point),
    /// Unread for less than the delay: still the same touch.
    Lost,
    /// Lifted, or unread for the whole delay.
    Up,
}

/// Joins touches that come back within the delay into one.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Debounce {
    contact: Contact,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Contact {
    #[default]
    Up,
    Down,
    /// Unread since then.
    Lost(Instant),
}

/// Still lost within `delay` of `since`, else lifted.
fn lose(since: Instant, now: Instant, delay: Duration) -> (Contact, Finger) {
    if now.saturating_duration_since(since) < delay {
        (Contact::Lost(since), Finger::Lost)
    } else {
        (Contact::Up, Finger::Up)
    }
}

impl Debounce {
    /// The finger, from the panel's reading `raw` at `now`.
    pub fn filter(&mut self, raw: Option<Point>, now: Instant, delay: Duration) -> Finger {
        let (contact, finger) = match (raw, self.contact) {
            (Some(at), _) => (Contact::Down, Finger::At(at)),
            (None, Contact::Up) => (Contact::Up, Finger::Up),
            (None, Contact::Down) => lose(now, now, delay),
            (None, Contact::Lost(since)) => lose(since, now, delay),
        };
        self.contact = contact;
        finger
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DELAY: Duration = Duration::from_millis(500);
    /// One vertical blank.
    const FRAME: Duration = Duration::from_micros(16_667);
    const HERE: Point = Point { x: 160, y: 120 };
    const THERE: Point = Point { x: 160, y: 80 };

    /// The fingers for raw readings, one a frame from `start`.
    fn fingers(raw: &[Option<Point>], delay: Duration) -> Vec<Finger> {
        let (mut debounce, start) = (Debounce::default(), Instant::now());
        (0..).zip(raw).map(|(frame, raw)| debounce.filter(*raw, start + FRAME * frame, delay)).collect()
    }

    /// `frames` readings of `raw` in a row.
    fn held(raw: Option<Point>, frames: usize) -> Vec<Option<Point>> {
        vec![raw; frames]
    }

    #[test]
    fn a_gap_shorter_than_the_delay_is_one_touch() {
        let raw = [held(Some(HERE), 2), held(None, 20), held(Some(HERE), 2)].concat();
        let expected = [vec![Finger::At(HERE); 2], vec![Finger::Lost; 20], vec![Finger::At(HERE); 2]].concat();
        assert_eq!(fingers(&raw, DELAY), expected);
    }

    #[test]
    fn a_longer_gap_lifts_once_as_the_delay_runs_out_then_touches_again() {
        let raw = [held(Some(HERE), 1), held(None, 40), held(Some(HERE), 1)].concat();
        let shown = fingers(&raw, DELAY);
        // Lost from the frame after the reading; up thirty later.
        assert_eq!(shown[1..31], [Finger::Lost; 30]);
        assert_eq!(shown[31..41], [Finger::Up; 10]);
        assert_eq!(shown[41], Finger::At(HERE));
    }

    #[test]
    fn a_touch_back_elsewhere_goes_on_from_there() {
        let raw = [Some(HERE), None, None, Some(THERE), None];
        assert_eq!(
            fingers(&raw, DELAY),
            [Finger::At(HERE), Finger::Lost, Finger::Lost, Finger::At(THERE), Finger::Lost]
        );
    }

    #[test]
    fn off_passes_every_reading_through() {
        let raw = [Some(HERE), None, Some(THERE), Some(HERE), None, None];
        let through = raw.map(|raw| raw.map_or(Finger::Up, Finger::At));
        assert_eq!(fingers(&raw, Duration::ZERO), through);
    }
}
