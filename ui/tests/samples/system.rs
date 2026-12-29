//! The System samples: New 3DS, old 3DS, and HOME limits.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Command, Fact, Gauge, Key, Line, List, Menu, MenuRow, Notice, Opens, Panel, Readings, Tab,
    Tone, Top, TopScreen,
};

use super::texts::{fill, text};
use super::{own, top};

pub(super) fn system_top() -> TopScreen {
    let cores = [
        Gauge::new("Core 0", "62%").with_level(62),
        Gauge::new("Core 1", "System"),
        Gauge::new("Core 2", "21%").with_level(21),
        Gauge::new("Core 3", "2%").with_level(2),
    ];
    let slots = [
        Gauge::new(&text(Label::GaugeHomeTitles), fill(Label::ValueItemsOf, &["125", "300"])).with_level(42),
        Gauge::new(&text(Label::GaugeDsiware), fill(Label::ValueItemsOf, &["3", "40"])).with_level(8),
    ];
    system_cores(("256 MB", "804"), &cores, slots)
}

/// An old 3DS has two cores and half the RAM.
pub(super) fn system_old_top() -> TopScreen {
    let cores = [Gauge::new("Core 0", "62%").with_level(62), Gauge::new("Core 1", "System")];
    let slots = [
        Gauge::new(&text(Label::GaugeHomeTitles), fill(Label::ValueItemsOf, &["125", "300"])).with_level(42),
        Gauge::new(&text(Label::GaugeDsiware), fill(Label::ValueItemsOf, &["3", "40"])).with_level(8),
    ];
    system_cores(("128 MB", "268"), &cores, slots)
}

fn system_limits_near_top() -> TopScreen {
    let cores = [
        Gauge::new("Core 0", "62%").with_level(62),
        Gauge::new("Core 1", "System"),
        Gauge::new("Core 2", "21%").with_level(21),
        Gauge::new("Core 3", "2%").with_level(2),
    ];
    let slots = [
        Gauge::new(&text(Label::GaugeHomeTitles), fill(Label::ValueItemsOf, &["290", "300"]))
            .with_level(97)
            .with_tone(Tone::Warn),
        Gauge::new(&text(Label::GaugeDsiware), fill(Label::ValueItemsOf, &["36", "40"]))
            .with_level(90)
            .with_tone(Tone::Warn),
    ];
    system_cores(("256 MB", "804"), &cores, slots)
}

fn system_limits_over_top() -> TopScreen {
    let cores = [
        Gauge::new("Core 0", "62%").with_level(62),
        Gauge::new("Core 1", "System"),
        Gauge::new("Core 2", "21%").with_level(21),
        Gauge::new("Core 3", "2%").with_level(2),
    ];
    let slots = [
        Gauge::new(&text(Label::GaugeHomeTitles), fill(Label::ValueItemsOf, &["300", "300"]))
            .with_level(100)
            .with_tone(Tone::Bad),
        Gauge::new(&text(Label::GaugeDsiware), fill(Label::ValueItemsOf, &["40", "40"]))
            .with_level(100)
            .with_tone(Tone::Bad),
    ];
    system_cores(("256 MB", "804"), &cores, slots)
}

fn limits_detail_body() -> Top {
    let fact = |label: Label, value: String, tone: Tone| Fact { label: text(label), value, tone, mark: None };
    let near = text(Label::LimitsStateNear);
    let thresholds = fill(
        Label::LimitsPairOf,
        &[&fill(Label::LimitsOfPlain, &["290", "300"]), &fill(Label::LimitsOfPlain, &["36", "40"])],
    );
    let rows = vec![
        fact(Label::LimitsHomeTitles, fill(Label::LimitsOfStatus, &["290", "300", &near]), Tone::Warn),
        fact(Label::LimitsDsiwareTitles, fill(Label::LimitsOfStatus, &["36", "40", &near]), Tone::Warn),
        fact(Label::LimitsFreeHome, own("10"), Tone::Plain),
        fact(Label::LimitsFreeDsiware, own("4"), Tone::Plain),
        fact(Label::LimitsThresholds, thresholds, Tone::Muted),
        fact(Label::LimitsCanMove, own("3 games"), Tone::Good),
    ];
    Top::Readings(Readings { title: text(Label::PanelHomeLimits), rows })
}

fn system_limits_detail_top() -> TopScreen {
    top(
        limits_detail_body(),
        &[
            (&[Key::A], &text(Label::ButtonMove)),
            (&[Key::Up, Key::Down], &text(Label::ControlScroll)),
            (&[Key::B], &text(Label::ControlBack)),
        ],
    )
}

fn system_limits_offload_top() -> TopScreen {
    top(limits_detail_body(), &[(&[Key::B], &text(Label::ControlCancel))])
}

fn system_limits_near_bottom() -> BottomScreen {
    let summary = fill(
        Label::LimitsSummary,
        &[&fill(Label::LimitsRatio, &["290", "300"]), &fill(Label::LimitsRatio, &["36", "40"])],
    );
    let row = |name: String, value: String, tone: Tone, opens: Opens| MenuRow {
        name,
        value,
        note: String::new(),
        tone,
        opens,
        is_enabled: true,
    };
    let rows = vec![
        row(text(Label::MenuPending), own("2"), Tone::Warn, Opens::Nothing),
        row(text(Label::MenuUnusedTickets), own("1"), Tone::Muted, Opens::Page),
        row(text(Label::MenuUnusedMods), own("0"), Tone::Muted, Opens::Page),
        row(text(Label::MenuHomeLimits), summary, Tone::Warn, Opens::Page),
        row(text(Label::MenuReboot), String::new(), Tone::Muted, Opens::Nothing),
        row(text(Label::MenuPowerOff), String::new(), Tone::Muted, Opens::Nothing),
    ];
    BottomScreen {
        tab: Tab::System,
        body: Bottom::Menu(Menu {
            title: text(Label::HeadSystem),
            note: format!("{} 0.40.0", ui::lang::app::NAME),
            has_back: false,
            rows: List { rows, cursor: Some(3), first: 4, total: 10 },
            shift: 0,
            actions: Vec::new(),
            header: None,
            picker: None,
        }),
        prompt: None,
        flow: None,
        held: None,
    }
}

fn system_limits_detail_bottom() -> BottomScreen {
    let row = |name: String, value: String, tone: Tone, is_enabled: bool| MenuRow {
        name,
        value,
        note: String::new(),
        tone,
        opens: Opens::Nothing,
        is_enabled,
    };
    let rows = vec![
        MenuRow::heading(text(Label::LimitsGroupOffload), own("3")),
        row(own("Orbit Runner"), text(Label::LimitsTagForwarder), Tone::Muted, false),
        row(own("Pixel Quest"), text(Label::LimitsTagRomIcon), Tone::Good, true),
        row(own("Sky Drift"), text(Label::LimitsTagDsiware), Tone::Muted, false),
        MenuRow::heading(text(Label::LimitsGroupGuidance), String::new()),
        row(text(Label::LimitsGuideRoms), String::new(), Tone::Muted, true),
    ];
    BottomScreen {
        tab: Tab::System,
        body: Bottom::Menu(Menu {
            title: text(Label::HeadHomeLimits),
            note: String::new(),
            has_back: true,
            rows: List { rows, cursor: Some(2), first: 0, total: 8 },
            shift: 0,
            actions: Vec::new(),
            header: None,
            picker: None,
        }),
        prompt: None,
        flow: None,
        held: None,
    }
}

fn system_limits_offload_bottom() -> BottomScreen {
    let notice = Notice {
        title: text(Label::LimitsOffloadTitle),
        lines: vec![
            Line::alone(own("Pixel Quest"), Tone::Plain),
            Line::alone(text(Label::LimitsOffloadIconOnly), Tone::Muted),
            Line::alone(text(Label::LimitsOffloadKeeps), Tone::Muted),
        ],
        progress: None,
        actions: vec![
            Command::new(Key::B, text(Label::ButtonCancel)),
            Command::new(Key::Y, text(Label::ButtonMoveToRomFolder)),
        ],
        pressed: None,
    };
    BottomScreen { tab: Tab::System, body: Bottom::Notice(notice), prompt: None, flow: None, held: None }
}

/// Top screens for HOME Menu limits samples.
pub(super) fn tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("system-limits-near", system_limits_near_top()),
        ("system-limits-over", system_limits_over_top()),
        ("system-limits-detail", system_limits_detail_top()),
        ("system-limits-offload", system_limits_offload_top()),
    ]
}

/// Bottom screens for HOME Menu limits samples.
pub(super) fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    vec![
        ("system-limits-near", system_limits_near_bottom()),
        ("system-limits-detail", system_limits_detail_bottom()),
        ("system-limits-offload", system_limits_offload_bottom()),
    ]
}

/// The console's RAM and clock, then its cores and storage.
fn system_cores((ram, mhz): (&str, &str), cores: &[Gauge], slots: [Gauge; 2]) -> TopScreen {
    let [home, dsiware] = slots;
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
            &text(Label::PanelStoragePower),
            vec![
                Gauge::new(&text(Label::GaugeSdCard), "76.4 GB free").with_level(36),
                Gauge::new(&text(Label::GaugeNand), "613 MB free").with_level(42),
                home,
                dsiware,
                Gauge::new("Battery", "53% · 31 °C").with_level(53),
            ],
        ),
    ];
    top(Top::System(panels), &[(&[Key::A], "Open")])
}
