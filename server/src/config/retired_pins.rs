//! NAND PINs that programs may still send, once turned.

use super::Pin;

/// How many are remembered.
const RETIRED_PINS: usize = 12;

/// They open nothing: they are answered as expired, uncounted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RetiredPins([Option<Pin>; RETIRED_PINS]);

impl RetiredPins {
    /// The first of `pins` that fit, each once.
    pub fn first_of(pins: impl IntoIterator<Item = Pin>) -> RetiredPins {
        let mut kept = RetiredPins::default();
        for pin in pins {
            if kept.has(pin) {
                continue;
            }
            let Some(free) = kept.0.iter_mut().find(|place| place.is_none()) else { break };
            *free = Some(pin);
        }
        kept
    }

    pub fn iter(&self) -> impl Iterator<Item = Pin> {
        self.0.into_iter().flatten()
    }

    pub fn has(&self, pin: Pin) -> bool {
        self.0.contains(&Some(pin))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pins(numbers: impl IntoIterator<Item = u32>) -> impl Iterator<Item = Pin> {
        numbers.into_iter().map(|number| Pin::parse(&format!("{number:06}")).unwrap())
    }

    #[test]
    fn the_first_twelve_are_kept_each_once() {
        assert_eq!(RetiredPins::first_of([]), RetiredPins::default());
        let kept = RetiredPins::first_of(pins([5, 7, 5]));
        assert!(kept.iter().eq(pins([5, 7])));
        let kept = RetiredPins::first_of(pins(0..20));
        assert!(kept.iter().eq(pins(0..12)));
        assert_eq!([11, 12].map(|n| pins([n]).all(|pin| kept.has(pin))), [true, false]);
    }
}
