//! Debug readings as the facts pages show them.

use ui::Label;
use ui::model::Table;

use crate::buttons::Buttons;

/// A page of facts.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Kernel,
    System,
    Battery,
    Hardware,
    Storage,
    Misc,
}

impl Section {
    pub const ALL: [Section; 6] =
        [Section::Kernel, Section::System, Section::Battery, Section::Hardware, Section::Storage, Section::Misc];

    pub fn label(self) -> Label {
        match self {
            Section::Kernel => Label::DiagKernel,
            Section::System => Label::DiagSystem,
            Section::Battery => Label::DiagBattery,
            Section::Hardware => Label::DiagHardware,
            Section::Storage => Label::DiagStorage,
            Section::Misc => Label::DiagMisc,
        }
    }

    /// Whether its values change while it is on screen.
    pub fn is_live(self) -> bool {
        matches!(self, Section::Battery | Section::Hardware)
    }
}

/// The controls at one moment.
pub struct PadReading {
    pub held: Buttons,
    pub down: Buttons,
    pub circle: (i16, i16),
    pub stick: (i16, i16),
    pub touch: Option<(u16, u16)>,
    /// Percent.
    pub slider: u8,
    pub volume: u8,
    pub is_home_held: bool,
    pub motion: MotionReading,
}

/// Raw words along three axes, as the console gives them.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[expect(clippy::min_ident_chars, reason = "the axes' own names")]
pub struct Raw {
    pub x: i16,
    pub y: i16,
    pub z: i16,
}

impl Raw {
    /// All zeros counts as no answer from the sensor.
    pub fn is_silent(self) -> bool {
        self == Raw::default()
    }
}

/// A gyroscope word, and its raw units per degree.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Gyro {
    pub raw: Raw,
    pub per_degree: f32,
}

/// This frame's sensors; none for one off, refused or unconvertible.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct MotionReading {
    pub accel: Option<Raw>,
    pub gyro: Option<Gyro>,
}

#[derive(Clone)]
pub struct Fact {
    pub label: Label,
    pub value: String,
    /// Identifies this console; hidden until asked for.
    pub is_identifier: bool,
}

/// The two screens' panel types.
pub struct Panels {
    pub upper: &'static str,
    pub lower: &'static str,
}

/// What stays the same while the app runs; read once.
pub struct Fixed {
    pub kernel: Vec<Fact>,
    pub system: Vec<Fact>,
    pub panels: Panels,
    pub sound: String,
    pub made: String,
    pub mcu: String,
    pub pmic_vendor: String,
    pub battery_vendor: String,
}

/// What the app holds that a page of facts shows.
pub struct Known<'a> {
    pub ip: &'a str,
    pub use_rate: &'a str,
}

/// Readings that take long; made off the screen thread.
#[derive(Clone)]
pub struct Slow {
    pub titles: String,
    pub tickets: String,
    pub cluster: Fact,
    pub storage: Table,
}
