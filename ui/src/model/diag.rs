//! Debug pages of labelled values, and live readings.

use super::{Pair, Tone};

/// One page of labelled values.
#[derive(Clone, PartialEq, Debug)]
pub struct Facts {
    pub title: String,
    pub rows: Vec<Pair>,
    /// Under the rows.
    pub table: Option<Table>,
}

/// Names with their values in columns.
#[derive(Clone, PartialEq, Debug)]
pub struct Table {
    /// One heading per column of values.
    pub head: Vec<String>,
    pub rows: Vec<TableRow>,
}

#[derive(Clone, PartialEq, Debug)]
pub struct TableRow {
    pub name: String,
    pub cells: Vec<String>,
}

/// A minute of readings over two panels.
#[derive(Clone, PartialEq, Debug)]
pub struct Monitor {
    pub graphs: Vec<Graph>,
    pub panels: Vec<Panel>,
}

/// Lines sharing one plot.
#[derive(Clone, PartialEq, Debug)]
pub struct Graph {
    pub title: String,
    pub traces: Vec<Trace>,
}

/// One graph line and its newest value.
#[derive(Clone, PartialEq, Debug)]
pub struct Trace {
    pub label: String,
    pub value: String,
    pub tone: Tone,
    /// Percent of the plot's height, oldest first.
    pub points: Vec<u8>,
}

/// The controls as the console reports them.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Pad {
    /// Held keys, in the console's own bit order.
    pub held: u32,
    pub is_home_held: bool,
    pub circle: (i16, i16),
    pub stick: (i16, i16),
    pub touch: Option<(u16, u16)>,
    /// Percent.
    pub slider: u8,
    /// Percent.
    pub volume: u8,
    pub motion: Motion,
}

/// A reading along the three axes.
#[derive(Clone, Copy, PartialEq, Debug)]
#[expect(clippy::min_ident_chars, reason = "the axes' own names")]
pub struct Axes {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

/// The motion sensors' readings; none where one gives nothing.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Motion {
    /// In g.
    pub accel: Option<Axes>,
    /// In degrees per second.
    pub gyro: Option<Axes>,
}

/// Readings under one heading.
#[derive(Clone, PartialEq, Debug)]
pub struct Panel {
    pub title: String,
    /// Shown at the heading's right end; empty for none.
    pub note: String,
    pub rows: Vec<Gauge>,
}

impl Panel {
    pub fn new(title: &str, rows: Vec<Gauge>) -> Panel {
        Panel { title: title.into(), note: String::new(), rows }
    }

    pub fn with_note(self, note: impl Into<String>) -> Panel {
        Panel { note: note.into(), ..self }
    }
}

/// One reading; `level` draws a bar, `history` a line.
#[derive(Clone, PartialEq, Debug)]
pub struct Gauge {
    pub label: String,
    pub value: String,
    /// Percent.
    pub level: Option<u8>,
    /// Fixed 0..100 percent history, oldest first.
    pub history: Option<Vec<u8>>,
    /// Value text and progress bar tone.
    pub tone: Tone,
}

impl Gauge {
    pub fn new(label: &str, value: impl Into<String>) -> Gauge {
        Gauge { label: label.into(), value: value.into(), level: None, history: None, tone: Tone::Plain }
    }

    pub fn with_level(self, percent: u8) -> Gauge {
        Gauge { level: Some(percent.min(100)), ..self }
    }

    pub fn with_history(self, points: Vec<u8>) -> Gauge {
        Gauge { history: Some(points), ..self }
    }

    pub fn with_tone(self, tone: Tone) -> Gauge {
        Gauge { tone, ..self }
    }
}
