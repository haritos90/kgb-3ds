//! The System samples: New 3DS and old 3DS panels.

use ui::lang::Label;
use ui::model::{Gauge, Key, Panel, Top, TopScreen};

use super::texts::{fill, text};
use super::top;

pub(super) fn system_top() -> TopScreen {
    let cores = [
        Gauge::new("Core 0", "62%").with_level(62),
        Gauge::new("Core 1", "System"),
        Gauge::new("Core 2", "21%").with_level(21),
        Gauge::new("Core 3", "2%").with_level(2),
    ];
    system_cores(("256 MB", "804"), &cores)
}

/// An old 3DS has two cores and half the RAM.
pub(super) fn system_old_top() -> TopScreen {
    let cores = [Gauge::new("Core 0", "62%").with_level(62), Gauge::new("Core 1", "System")];
    system_cores(("128 MB", "268"), &cores)
}

/// The console's RAM and clock, then its cores.
fn system_cores((ram, mhz): (&str, &str), cores: &[Gauge]) -> TopScreen {
    let panels = vec![
        Panel::new(
            &text(Label::PanelConsole),
            vec![
                Gauge::new("Model", "New 3DS XL"),
                Gauge::new("System", "11.17.0-50U"),
                Gauge::new("RAM", ram),
                Gauge::new("Address", "192.168.1.168"),
                Gauge::new("Uptime", "1:02:13"),
            ],
        ),
        Panel::new(
            &text(Label::PanelLoad),
            cores.iter().cloned().chain([Gauge::new("App RAM", "12 / 64 MB").with_level(18)]).collect(),
        )
        .with_note(fill(Label::PanelClock, &[mhz])),
        Panel::new(
            "Network",
            vec![
                Gauge::new("Wi-Fi", "Home Wi-Fi · 3 / 3"),
                Gauge::new("Receiving", "1.4 MB/s"),
                Gauge::new("Sending", "12.4 KB/s"),
                Gauge::new("Devices", "2"),
            ],
        ),
        Panel::new(
            "Storage and power",
            vec![
                Gauge::new("SD card", "76.4 GB free").with_level(36),
                Gauge::new("NAND", "613 MB free").with_level(42),
                Gauge::new("Battery", "53% · 31 °C").with_level(53),
            ],
        ),
    ];
    top(Top::System(panels), &[(&[Key::A], "Open")])
}
