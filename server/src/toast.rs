//! Brief notes over both screens, from `toasts.tsv`.

use std::time::Duration;

use lang::Label;

use crate::period::{TOAST_ERROR, TOAST_SHORT, TOAST_WARNING};

/// What a toast is about; sets its colour and time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// Work under way; shown until replaced.
    Pending,
    Info,
    Success,
    Warning,
    Error,
}

impl Kind {
    /// Its time; none until replaced.
    pub fn shown(self) -> Option<Duration> {
        match self {
            Kind::Pending => None,
            Kind::Info | Kind::Success => Some(TOAST_SHORT),
            Kind::Warning => Some(TOAST_WARNING),
            Kind::Error => Some(TOAST_ERROR),
        }
    }
}

include!(concat!(env!("OUT_DIR"), "/toasts.rs"));

impl Toast {
    pub fn kind(self) -> Kind {
        KINDS[self as usize]
    }

    /// The translation that gives the toast's text.
    pub fn label(self) -> Label {
        LABELS[self as usize]
    }

    /// How long it shows; none until replaced.
    pub fn shown(self) -> Option<Duration> {
        SHOWN_MS[self as usize]
            .map(|milliseconds| Duration::from_millis(milliseconds.into()))
            .or_else(|| self.kind().shown())
    }
}

#[cfg(test)]
mod tests {
    use lang::Language;

    use super::*;

    #[test]
    fn every_toast_has_its_own_label() {
        let mut labels: Vec<_> = Toast::ALL.iter().map(|toast| toast.label().key()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), Toast::ALL.len());
    }

    #[test]
    fn every_toast_renders_with_its_values() {
        for toast in Toast::ALL {
            let text = Language::DEFAULT.text(toast.label());
            let gaps = text.matches("{}").count();
            let values = vec!["v"; gaps];
            assert!(!Language::DEFAULT.fill(toast.label(), &values).contains("{}"), "{toast:?}");
        }
    }

    #[test]
    fn a_kind_sets_the_time() {
        assert_eq!(Kind::Pending.shown(), None);
        assert_eq!(Kind::Success.shown(), Some(Duration::from_millis(1500)));
        assert_eq!(Kind::Info.shown(), Some(Duration::from_millis(1500)));
        assert_eq!(Kind::Warning.shown(), Some(Duration::from_secs(2)));
        assert_eq!(Kind::Error.shown(), Some(Duration::from_millis(2500)));
    }

    #[test]
    fn the_screenshot_rows_keep_their_looks() {
        assert_eq!(
            (Toast::ScreenshotSaved.kind(), Toast::ScreenshotSaved.shown()),
            (Kind::Success, Some(Duration::from_millis(1500)))
        );
        assert_eq!(Toast::ScreenshotNotSaved.kind(), Kind::Error);
        assert_eq!(Toast::ScreenshotNotSaved.shown(), Some(Duration::from_secs(2)));
        assert_eq!(Toast::ScreenshotBusy.shown(), None);
        assert_eq!(Toast::ScreenshotSaving.kind(), Kind::Pending);
    }
}
