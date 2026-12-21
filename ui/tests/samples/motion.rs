//! The motion card: still, moved, and silent sensors.

use ui::model::{Axes, Bottom, BottomScreen, Motion, Pad, Tab};

/// Raw units per g, and per degree per second.
const RAW_PER_G: f32 = 512.0;
const RAW_PER_DEGREE: f32 = 14.375;

fn axes(values: [f32; 3]) -> Axes {
    Axes { x: values[0], y: values[1], z: values[2] }
}

/// Lying flat and still: gravity on one axis.
pub fn still() -> Motion {
    Motion { accel: Some(axes([0.012, -0.018, 1.002])), gyro: Some(axes([0.3, -0.2, 0.1])) }
}

/// Tilted and turning.
pub fn moved() -> Motion {
    Motion { accel: Some(axes([0.312, -0.781, 0.524])), gyro: Some(axes([84.2, -131.5, 12.0])) }
}

/// The largest and smallest words a sensor can give.
fn extreme() -> Motion {
    let (high, low) = (f32::from(i16::MAX), f32::from(i16::MIN));
    Motion {
        accel: Some(axes([high / RAW_PER_G, low / RAW_PER_G, 0.5])),
        gyro: Some(axes([low / RAW_PER_DEGREE, high / RAW_PER_DEGREE, -1000.0])),
    }
}

/// A fast spin, to show the thousands mark.
pub fn spinning() -> Motion {
    Motion { accel: Some(axes([-0.312, 0.781, -0.524])), gyro: Some(axes([1234.0, -56.0, 7.0])) }
}

/// The screen of `pad`, with the touch screen's tab.
pub fn on_pad(pad: Pad) -> BottomScreen {
    BottomScreen { tab: Tab::System, body: Bottom::Pad(pad), prompt: None, flow: None, held: None }
}

/// The controls at rest with `motion`.
fn resting(motion: Motion) -> BottomScreen {
    on_pad(Pad { circle: (3, -2), stick: (0, 1), slider: 42, volume: 63, motion, ..Pad::default() })
}

/// Every touch screen of the motion samples, by file name.
pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("pad-still", resting(still())),
        ("pad-extreme", resting(extreme())),
        ("pad-unknown", resting(Motion::default())),
        ("pad-no-gyro", resting(Motion { gyro: None, ..still() })),
    ]
}
