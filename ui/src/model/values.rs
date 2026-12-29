//! Small named values the models share.

use super::{Key, Tone};

/// A label and its value, such as a fact.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Pair {
    pub label: String,
    pub value: String,
}

impl Pair {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Pair {
        Pair::of(label.into(), value.into())
    }

    #[inline(never)]
    #[optimize(size)]
    fn of(label: String, value: String) -> Pair {
        Pair { label, value }
    }
}

/// A line of text in its tone.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Line {
    pub text: String,
    pub tone: Tone,
    /// Takes a row to itself, even where it would share.
    pub is_alone: bool,
    /// A link's host, shown by its end before `text`.
    pub host: Option<String>,
    /// A path: a long one keeps its end.
    pub is_path: bool,
    /// Shown only with the line above it.
    pub is_bound: bool,
}

impl Line {
    pub fn new(text: impl Into<String>, tone: Tone) -> Line {
        Line::of(text.into(), tone)
    }

    #[inline(never)]
    #[optimize(size)]
    fn of(text: String, tone: Tone) -> Line {
        Line { text, tone, is_alone: false, host: None, is_path: false, is_bound: false }
    }

    /// A line that keeps its row to itself.
    pub fn alone(text: impl Into<String>, tone: Tone) -> Line {
        Line::alone_of(text.into(), tone)
    }

    #[inline(never)]
    #[optimize(size)]
    fn alone_of(text: String, tone: Tone) -> Line {
        Line { is_alone: true, ..Line::of(text, tone) }
    }

    /// What the line above needs, on its own row.
    pub fn bound(text: impl Into<String>, tone: Tone) -> Line {
        Line::bound_of(text.into(), tone)
    }

    #[inline(never)]
    #[optimize(size)]
    fn bound_of(text: String, tone: Tone) -> Line {
        Line { is_bound: true, ..Line::alone_of(text, tone) }
    }

    /// A path on its own row, in plain ink.
    pub fn path(path: impl Into<String>) -> Line {
        Line::path_of(path.into())
    }

    #[inline(never)]
    #[optimize(size)]
    fn path_of(path: String) -> Line {
        Line { is_path: true, ..Line::alone_of(path, Tone::Plain) }
    }

    /// A link on its own row: host, then `name`.
    pub fn link(host: impl Into<String>, name: impl Into<String>) -> Line {
        Line::link_of(host.into(), name.into())
    }

    #[inline(never)]
    #[optimize(size)]
    fn link_of(host: String, name: String) -> Line {
        Line { host: Some(host), ..Line::alone_of(name, Tone::Plain) }
    }
}

/// Done and in all, drawn as a bar.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Progress {
    pub done: u64,
    pub total: u64,
}

/// A button the model names: its key and label.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Command {
    pub key: Key,
    pub label: String,
}

impl Command {
    pub fn new(key: Key, label: impl Into<String>) -> Command {
        Command::of(key, label.into())
    }

    #[inline(never)]
    #[optimize(size)]
    fn of(key: Key, label: String) -> Command {
        Command { key, label }
    }
}

/// The time a sign-in code has left, in whole seconds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CodeTimer {
    pub seconds: u64,
}

/// Whom the web page lets in.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum WebAccess {
    /// Those who type the PIN or hold a QR code.
    #[default]
    Pin,
    /// Anyone on the network.
    Open,
}

/// A PIN's whole seconds left of its `period`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PinClock {
    pub left: u8,
    pub period: u8,
}

/// A speed test's result: label, large value and unit.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Speed {
    pub label: String,
    pub value: String,
    pub unit: String,
}

/// Colour band of a status-row CPU or RAM gauge.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum MarkBand {
    Normal,
    Warning,
    Error,
}

/// Displayed state of one status-row gauge.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct MarkGauge {
    /// Filled rows, 0 to 10.
    pub rows: u8,
    pub band: MarkBand,
}

impl MarkGauge {
    /// Quantizes `percent` into fill rows and a band.
    pub const fn from_percent(percent: u8) -> MarkGauge {
        let clamped = if percent > 100 { 100 } else { percent };
        let rows = clamped.div_ceil(10);
        let band = if clamped >= 90 {
            MarkBand::Error
        } else if clamped >= 70 {
            MarkBand::Warning
        } else {
            MarkBand::Normal
        };
        MarkGauge { rows, band }
    }
}

/// Optional CPU and RAM marks drawn before the clock.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct StatusMarks {
    pub cpu: Option<MarkGauge>,
    pub ram: Option<MarkGauge>,
}

impl StatusMarks {
    /// Builds displayed mark states from optional percentages.
    pub const fn from_percents(cpu: Option<u8>, ram: Option<u8>) -> StatusMarks {
        StatusMarks {
            cpu: match cpu {
                Some(value) => Some(MarkGauge::from_percent(value)),
                None => None,
            },
            ram: match ram {
                Some(value) => Some(MarkGauge::from_percent(value)),
                None => None,
            },
        }
    }
}
