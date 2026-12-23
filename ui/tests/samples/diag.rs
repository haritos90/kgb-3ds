//! The debug pages.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Command, Facts, Gauge, Graph, Key, List, Menu, MenuRow, Monitor, Opens, Pad, Pair, Panel,
    Place, Tab, Table, TableRow, Tone, Top, TopScreen, Trace,
};
use ui::screens::MENU_WINDOW;

use super::texts::{fill, language, text};
use super::{own, pairs, top};

/// Sixty one-second samples across a gentle curve ending at `end`.
fn ram_curve(start: i32, mid: i32, end: i32) -> Vec<u8> {
    (0..60)
        .map(|i| {
            let value = if i < 30 { start + (mid - start) * i / 30 } else { mid + (end - mid) * (i - 30) / 29 };
            let ripple = ((i * 3) % 5) - 2;
            let raw = if i == 59 { end } else { value + ripple };
            raw.clamp(0, 100) as u8
        })
        .collect()
}

pub fn monitor_top() -> TopScreen {
    let cores: &[(&str, &str, &[u8])] =
        &[("C0", "62%", &[35, 44, 40, 61, 57, 70, 66, 74, 61, 68, 63, 62]), ("C1", "System", &[])];
    let areas = [
        ("64 / 64 MB", 100, ram_curve(74, 92, 100)),
        ("31 / 44 MB", 70, ram_curve(52, 64, 70)),
        ("17 / 20 MB", 85, ram_curve(60, 78, 85)),
    ];
    monitor_cores(("128 MB", areas), cores)
}

/// A New 3DS: four cores, one of them unmeasured.
pub fn monitor_new_top() -> TopScreen {
    let cores: &[(&str, &str, &[u8])] = &[
        ("C0", "62%", &[35, 44, 40, 61, 57, 70, 66, 74, 61, 68, 63, 62]),
        ("C1", "System", &[]),
        ("C2", "21%", &[12, 17, 15, 26, 22, 28, 24, 35, 26, 22, 24, 21]),
        ("C3", "100%", &[4, 2, 4, 2, 6, 2, 4, 2, 4, 2, 4, 2]),
    ];
    let areas = [
        ("64 / 124 MB", 51, ram_curve(34, 46, 51)),
        ("71 / 100 MB", 71, ram_curve(58, 66, 71)),
        ("26 / 32 MB", 81, ram_curve(68, 76, 81)),
    ];
    monitor_cores(("256 MB", areas), cores)
}

/// Nearly full RAM across all three areas from lower use.
pub fn monitor_nearly_full_top() -> TopScreen {
    let cores: &[(&str, &str, &[u8])] = &[
        ("C0", "88%", &[48, 56, 62, 71, 79, 82, 85, 90, 86, 89, 87, 88]),
        ("C1", "System", &[]),
        ("C2", "74%", &[30, 38, 45, 52, 60, 64, 68, 72, 70, 75, 73, 74]),
        ("C3", "41%", &[18, 22, 26, 31, 35, 39, 44, 40, 42, 39, 40, 41]),
    ];
    let areas = [
        ("123 / 124 MB", 99, ram_curve(55, 86, 99)),
        ("94 / 100 MB", 94, ram_curve(62, 82, 94)),
        ("32 / 32 MB", 100, ram_curve(70, 92, 100)),
    ];
    monitor_cores(("256 MB", areas), cores)
}

/// Zero, one and two samples across the three memory areas.
pub fn monitor_start_top() -> TopScreen {
    let cores: &[(&str, &str, &[u8])] =
        &[("C0", "24%", &[24]), ("C1", "System", &[]), ("C2", "12%", &[10, 12]), ("C3", "6%", &[6, 6])];
    let areas = [("64 / 124 MB", 51, Vec::new()), ("70 / 100 MB", 70, vec![70]), ("26 / 32 MB", 81, vec![38, 81])];
    monitor_cores(("256 MB", areas), cores)
}

/// Memory row text, current percent and history points.
type Area = (&'static str, u8, Vec<u8>);

/// The installed RAM and the areas' use, then the cores.
fn monitor_cores((ram, areas): (&str, [Area; 3]), cores: &[(&str, &str, &[u8])]) -> TopScreen {
    let trace = |label: &str, value: &str, tone: Tone, points: &[u8]| Trace {
        label: own(label),
        value: own(value),
        tone,
        points: points.to_vec(),
    };
    let mut tones = [Tone::Accent, Tone::Good, Tone::Warn].into_iter();
    let cores = cores.iter().map(|(label, value, points)| {
        let tone = if points.is_empty() { Tone::Muted } else { tones.next().unwrap_or(Tone::Plain) };
        trace(label, value, tone, points)
    });
    let graphs = vec![
        Graph { title: own("CPU"), traces: cores.collect() },
        Graph {
            title: own("Network"),
            traces: vec![
                trace("In", "1.4 MB/s", Tone::Accent, &[20, 34, 70, 74, 79, 72, 81, 76, 79, 74, 81, 79]),
                trace("Out", "12.4 KB/s", Tone::Good, &[1, 1, 3, 1, 1, 3, 1, 1, 3, 1, 1, 3]),
            ],
        },
    ];
    let panels = vec![
        Panel::new(
            "Memory",
            ["Application", "System", "Base"]
                .into_iter()
                .zip(areas)
                .map(|(name, (value, level, points))| Gauge::new(name, value).with_level(level).with_history(points))
                .collect(),
        )
        .with_note(ram),
        Panel::new(
            "Card and power",
            vec![
                Gauge::new("Card busy", "47%").with_level(47),
                Gauge::new("SD free", "76.4 GB").with_level(36),
                Gauge::new("Battery", "53% · 31 °C").with_level(53),
            ],
        ),
    ];
    top(Top::Monitor(Monitor { graphs, panels }), &[(&[Key::B], "Back")])
}

pub fn monitor_bottom() -> BottomScreen {
    monitor_page(0, (4, "804"))
}

/// The list at its last row, on a New 3DS.
pub fn monitor_bottom_end() -> BottomScreen {
    monitor_page(11, (4, "804"))
}

/// The same on an old 3DS.
pub fn monitor_old_bottom_end() -> BottomScreen {
    monitor_page(11, (2, "268"))
}

/// The list at row `cursor`, the ARM11's `cores` and `mhz`.
fn monitor_page(cursor: usize, (cores, mhz): (usize, &str)) -> BottomScreen {
    let row = |name: &str, value: &str| MenuRow {
        name: own(name),
        value: own(value),
        note: String::new(),
        tone: Tone::Muted,
        opens: Opens::Nothing,
        is_enabled: true,
    };
    let arm11 = fill(Label::MonitorArm11Value, &[&language().locale().counted(Label::MonitorCores, cores), mhz]);
    let rows = vec![
        row("Wi-Fi", "Home network"),
        row("Address", "192.168.1.168"),
        row("Socket buffers", "48 / 48 KiB"),
        row("Read waits", "27%"),
        row("Write waits", "41%"),
        row("Transfers", "1 · 0 queued"),
        row("App memory", "12 / 64 MB"),
        row("App heap", "5 / 55 MB"),
        row("Linear heap", "2 / 4 MB"),
        row(&text(Label::MonitorArm11), &arm11),
        row(&text(Label::MonitorArm9), &text(Label::MonitorArm9Role)),
        row(&text(Label::MonitorArm7), &text(Label::MonitorArm7Role)),
    ];
    let total = rows.len();
    let mut place = Place::default();
    place.jump(cursor, total, MENU_WINDOW);
    let menu = Menu {
        title: own("Monitor"),
        note: String::new(),
        has_back: true,
        rows: place.list(total, MENU_WINDOW, |i| rows[i].clone()),
        shift: place.shift(total, MENU_WINDOW),
        actions: Vec::new(),
        header: None,
        picker: None,
    };
    BottomScreen { tab: Tab::System, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

pub fn diag_top() -> TopScreen {
    let body = Facts {
        title: own("Kernel"),
        rows: pairs(&[
            ("Kernel version", "2.57-0"),
            ("FIRM version", "2.57-0"),
            ("System version", "11.17.0-50J"),
            ("Initial version", "9.0.0-20J"),
            ("SD CID", "0123456789ABCDEF0123456789ABCDEF"),
            ("NAND CID", "Hidden"),
            ("Device ID", "Hidden"),
        ]),
        table: None,
    };
    top(Top::Facts(body), &[(&[Key::X], "Show IDs"), (&[Key::B], "Back")])
}

/// Storage: a fact, then a table by medium.
pub fn storage_top(cells: [[&str; 3]; 4]) -> TopScreen {
    let names = ["SD card", "CTR NAND", "TWL NAND", "TWL photo"];
    let table = Table {
        head: ["Free", "Used", "Total"].map(own).to_vec(),
        rows: names
            .iter()
            .zip(cells)
            .map(|(name, cells)| TableRow { name: own(name), cells: cells.map(own).to_vec() })
            .collect(),
    };
    let body = Facts { title: own("Storage"), rows: pairs(&[("SD cluster", "32 KB")]), table: Some(table) };
    top(Top::Facts(body), &[(&[Key::X], "Show IDs"), (&[Key::B], "Back")])
}

pub fn diag_bottom() -> BottomScreen {
    diag_bottom_at(0)
}

/// The Diagnostics list with the cursor on section `cursor`.
fn diag_bottom_at(cursor: usize) -> BottomScreen {
    let row = |name: &str| MenuRow {
        name: own(name),
        value: String::new(),
        note: String::new(),
        tone: Tone::Muted,
        opens: Opens::Nothing,
        is_enabled: true,
    };
    let names = ["Kernel", "System", "Battery", "Hardware", "Storage", "Misc"];
    let rows: Vec<MenuRow> = names.into_iter().map(row).collect();
    let menu = Menu {
        title: own("Diagnostics"),
        note: String::new(),
        has_back: true,
        rows: List { total: rows.len(), rows, cursor: Some(cursor), first: 0 },
        shift: 0,
        actions: Vec::new(),
        header: Some(Command::new(Key::X, own("Show IDs"))),
        picker: None,
    };
    BottomScreen { tab: Tab::System, body: Bottom::Menu(menu), prompt: None, flow: None, held: None }
}

/// The Battery page with a given Use rate.
fn battery_top(use_rate: String, is_charging: bool) -> TopScreen {
    let row = |label: Label, value: String| Pair::new(text(label), value);
    let (charging, adapter) = if is_charging { ("Yes", "Connected") } else { ("No", "Disconnected") };
    let rows = vec![
        row(Label::DiagLevel, fill(Label::PercentSmall, &["53"])),
        row(Label::DiagCharging, own(charging)),
        row(Label::DiagVoltage, fill(Label::DiagVolts, &["3.74"])),
        row(Label::DiagTemperature, fill(Label::DiagCelsius, &["31"])),
        row(Label::DiagUseRate, use_rate),
        row(Label::DiagAdapter, own(adapter)),
        row(Label::DiagMcuFirmware, own("2.2")),
        row(Label::DiagPmicVendor, own("2")),
        row(Label::DiagBatteryVendor, own("1")),
    ];
    let body = Facts { title: text(Label::DiagBattery), rows, table: None };
    top(Top::Facts(body), &[(&[Key::X], "Show IDs"), (&[Key::B], "Back")])
}

/// The Battery page for each state of the Use rate.
pub fn battery_tops() -> Vec<(&'static str, TopScreen)> {
    vec![
        ("diag-battery", battery_top(fill(Label::DiagUseRateFigure, &["24", "1.2", "8"]), false)),
        ("diag-battery-measuring", battery_top(text(Label::DiagUseRateMeasuring), false)),
        ("diag-battery-under", battery_top(fill(Label::DiagUseRateUnder, &["6"]), false)),
        ("diag-battery-charging", battery_top(text(Label::DiagUseRateCharging), true)),
    ]
}

pub fn battery_bottoms() -> Vec<(&'static str, BottomScreen)> {
    ["diag-battery", "diag-battery-measuring", "diag-battery-under", "diag-battery-charging"]
        .into_iter()
        .map(|name| (name, diag_bottom_at(2)))
        .collect()
}

pub fn pad() -> Pad {
    Pad {
        held: 1 | 1 << 9 | 1 << 6 | 1 << 28 | 1 << 15,
        is_home_held: false,
        circle: (118, -64),
        stick: (-40, 90),
        touch: Some((130, 214)),
        slider: 42,
        volume: 63,
        motion: super::motion::moved(),
    }
}

pub const STORAGE: [[&str; 3]; 4] = [
    ["76.4 GB", "42.8 GB", "119.2 GB"],
    ["613.0 MB", "290.0 MB", "903.0 MB"],
    ["85.5 MB", "30.5 MB", "116.0 MB"],
    ["20.4 MB", "6.6 MB", "27.0 MB"],
];

/// The widest figures.
pub const STORAGE_WIDE: [[&str; 3]; 4] = [
    ["119.2 GB", "119.2 GB", "119.2 GB"],
    ["1023.9 MB", "1023.9 MB", "1023.9 MB"],
    ["--", "--", "--"],
    ["1023.9 MB", "1023.9 MB", "1023.9 MB"],
];
