//! A raised toast, as drawn over both screens.

use std::time::{Duration, Instant};

use server::screenshot::Wait;
use server::toast::Toast;
use ui::Label;
use ui::model::Tone;

use crate::language;
use crate::view;

/// A toast asked for, with the values for its gaps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raised {
    pub toast: Toast,
    pub values: Vec<String>,
}

impl Raised {
    pub fn new(toast: Toast, values: &[&str]) -> Raised {
        Raised { toast, values: values.iter().map(ToString::to_string).collect() }
    }

    /// Its text in the current language.
    pub fn text(&self) -> String {
        let values: Vec<&str> = self.values.iter().map(String::as_str).collect();
        language::fill(self.toast.label(), &values)
    }
}

/// A toast with its text filled, until it goes.
pub struct Shown {
    pub text: String,
    pub tone: Tone,
    /// The table row; none for a plain note.
    pub toast: Option<Toast>,
    until: Option<Instant>,
}

impl Shown {
    /// Raises `toast` with `values` in its text gaps.
    pub fn raise(toast: Toast, values: &[&str], now: Instant) -> Shown {
        Shown::raised(&Raised::new(toast, values), now)
    }

    /// Shows `raised` from `now` for its time.
    pub fn raised(raised: &Raised, now: Instant) -> Shown {
        let toast = raised.toast;
        let until = toast.shown().map(|shown| now + shown);
        Shown { text: raised.text(), tone: view::toast_tone(toast.kind()), toast: Some(toast), until }
    }

    /// A plain note of `label` for `shown`.
    pub fn plain(label: Label, shown: Duration, now: Instant) -> Shown {
        Shown { text: language::string(label), tone: Tone::Plain, toast: None, until: Some(now + shown) }
    }

    /// Whether it stays until another replaces it.
    pub fn is_pending(&self) -> bool {
        self.until.is_none()
    }

    pub fn is_over(&self, now: Instant) -> bool {
        self.until.is_some_and(|until| now >= until)
    }
}

/// The toast that tells of `wait`.
pub fn of_wait(wait: Wait) -> Toast {
    match wait {
        Wait::Saving => Toast::ScreenshotSaving,
        Wait::Busy => Toast::ScreenshotBusy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pending_toast_stays_and_a_success_goes() {
        let now = Instant::now();
        let waiting = Shown::raise(of_wait(Wait::Saving), &[], now);
        assert!(waiting.is_pending() && !waiting.is_over(now + Duration::from_secs(60)));
        let saved = Shown::raise(Toast::ScreenshotSaved, &["/3ds"], now);
        assert!(!saved.is_over(now) && saved.is_over(now + Duration::from_millis(1500)));
        assert_eq!((saved.tone, waiting.tone), (Tone::Good, Tone::Muted));
    }

    #[test]
    fn a_toast_fills_its_values() {
        let shown = Shown::raise(Toast::ScreenshotNotSaved, &["no card"], Instant::now());
        assert!(shown.text.contains("no card") && shown.tone == Tone::Bad);
    }
}
