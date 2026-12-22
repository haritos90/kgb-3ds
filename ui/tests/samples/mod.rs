//! Sample data and edge cases.

#![expect(clippy::large_unopt_stack_frames, clippy::panic, reason = "host-only preview and test sample builders")]

mod activity;
mod activity_downloads;
mod activity_paths;
mod activity_sizes;
mod activity_times;
mod browse;
mod browse_bottom;
mod catalog;
mod clocks;
mod convert;
pub mod dates;
mod debug;
mod diag;
mod ds_launch;
mod dump;
pub mod editor;
mod firms;
mod font_test;
mod forwarders;
mod game_card;
mod game_patching;
mod held;
mod home;
mod install_counts;
mod installs;
mod job_kinds;
mod jobs;
mod lists;
pub mod log;
pub mod motion;
pub mod music;
mod nand;
pub mod notes;
mod notice;
pub mod numbers;
mod page_pin;
pub mod pager;
mod paste;
pub mod picture;
mod qr;
pub mod reader;
mod refusals;
mod restart;
mod retro_games;
mod roms;
mod save_storage;
mod scan;
mod search;
mod settings;
mod setup;
mod status_marks;
mod store;
mod sweep;
mod system;
pub mod texts;
mod tickets;
mod title_describe;
mod title_game_file;
mod title_menus;
mod title_more;
mod title_pages;
mod title_places;
mod title_reading;
mod title_remove;
mod title_saves;
mod title_table;
mod title_types;
mod titles;
mod undo;
mod updates;

use server::time::DateFormat;
use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Hint, Home, Icon, Key, List, Menu, MenuRow, Opens, Pair, PinClock, Serve, SettingHelp,
    Status, Tab, Tone, Top, TopScreen, WebAccess,
};

use system::{system_old_top, system_top};
use texts::{capital, fill, language, text};

const GB: f64 = 1024.0 * 1024.0 * 1024.0;
const MB: f64 = 1024.0 * 1024.0;
const LONG_FILE: &str = "Moonlit Keep - Symphony of the Dusk (USA) (Track 1) [Redump] [T-En by Gemini v1.1].bin";
const LONG_TITLE: &str = "The Harbor Lights: Lantern of Dusk 3D Master Voyage Collector's Edition (Europe)";

fn own(text: &str) -> String {
    text.to_string()
}

/// A sample row's size: the whole when waiting, else none.
fn sized(kind: ui::model::Kind) -> ui::model::RowSize {
    if kind == ui::model::Kind::Queued { ui::model::RowSize::Whole } else { ui::model::RowSize::None }
}

fn pairs(list: &[(&str, &str)]) -> Vec<Pair> {
    list.iter().map(|(label, value)| Pair::new(*label, *value)).collect()
}

fn hints(list: &[(&[Key], &str)]) -> Vec<Hint> {
    let general = |(keys, _): &&(&[Key], &str)| keys.iter().any(|key| key.is_general());
    list.iter().filter(general).map(|(keys, label)| Hint::new(keys.to_vec(), own(label))).collect()
}

/// A stand-in for a title's own icon.
fn art(n: usize, hue: u32) -> Icon {
    let pixels = (0..n * n).map(|i| {
        let (x, y) = ((i % n) as u32 * 255 / n as u32, (i / n) as u32 * 255 / n as u32);
        let (dx, dy) = (x as i32 - 128, y as i32 - 128);
        let disc = dx * dx + dy * dy < 70 * 70;
        let (red, green, blue) = match (hue % 3, disc) {
            (_, true) => (240, 240 - y / 3, 200 - x / 2),
            (0, _) => (40 + x / 2, 90 + y / 3, 200),
            (1, _) => (200, 60 + x / 2, 70 + y / 3),
            _ => (50 + y / 3, 170, 90 + x / 2),
        };
        ((red >> 3) << 11 | (green >> 2) << 5 | blue >> 3) as u16
    });
    pixels.collect()
}

fn status() -> Status {
    Status {
        version: own("0.3.0"),
        date: dates::full("2026-11-25"),
        clock: own("14:05"),
        battery: Some(53),
        is_charging: false,
        wifi: 3,
        is_debug: false,
        has_nand_access: false,
        web: WebAccess::Pin,
        marks: None,
    }
}

/// Home's facts under the app's labels: uptime, devices, amounts.
fn home_facts(values: [&str; 5]) -> Vec<Pair> {
    let labels = [Label::FactUptime, Label::HomeDevices, Label::FactReceived, Label::FactSent, Label::FactSdFree];
    labels.into_iter().zip(values).map(|(label, value)| Pair::new(text(label), value)).collect()
}

fn top(body: Top, list: &[(&[Key], &str)]) -> TopScreen {
    TopScreen { status: status(), body, hints: hints(list), has_tabs: true, screenshot: None, held: None }
}

fn home_top() -> TopScreen {
    let body = Home {
        serve: Serve::On,
        note: String::new(),
        address: own("http://kgb.local"),
        second: own("http://192.168.1.168"),
        pin: Some(own("112233")),
        nand_pin: None,
        clock: Some(PinClock { left: 18, period: 30 }),
        nand_clock: None,
        facts: home_facts(["1:02:13", "2", "3.2 GB", "114.4 MB", "76.4 GB"]),
        log: log::lines(&log::LOG[..9]).into(),
    };
    let list: &[(&[Key], &str)] =
        &[(&[Key::A], "Stop"), (&[Key::X], "QR"), (&[Key::Select], "Screens off"), (&[Key::Start], "Exit")];
    top(Top::Home(body), list)
}

/// Home whose log holds one line of each type.
fn home_types() -> TopScreen {
    let mut screen = home_top();
    let Top::Home(home) = &mut screen.body else { panic!() };
    home.log = log::lines(log::TYPES).into();
    screen
}

/// A sample speed line, a sample a second.
fn history(peak: u32) -> Vec<u32> {
    const CURVE: [u32; 29] =
        [22, 20, 14, 12, 13, 9, 10, 8, 12, 9, 7, 10, 8, 11, 24, 26, 15, 10, 8, 9, 7, 8, 10, 7, 9, 8, 10, 7, 9];
    let at = |i: usize| f64::from(32 - CURVE[i]) / 25.0 * f64::from(peak);
    let sample = |second: usize| {
        let position = second as f64 * 28.0 / 59.0;
        let i = (position as usize).min(27);
        (at(i) + (at(i + 1) - at(i)) * (position - i as f64)) as u32
    };
    (0..60).map(sample).collect()
}

fn menu(
    title: &str,
    note: &str,
    has_back: bool,
    rows: &[(&str, &str, Tone, Opens)],
    view: (usize, usize, usize),
) -> BottomScreen {
    let rows = rows.iter().map(|(name, value, tone, opens)| MenuRow {
        name: own(name),
        value: own(value),
        note: String::new(),
        tone: *tone,
        opens: *opens,
        is_enabled: true,
    });
    let list = List { rows: rows.collect(), cursor: Some(view.0), first: view.1, total: view.2 };
    BottomScreen {
        tab: Tab::System,
        body: Bottom::Menu(Menu {
            title: own(title),
            note: own(note),
            has_back,
            rows: list,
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

fn system_bottom() -> BottomScreen {
    let rows = [
        ("Settings", "", Tone::Plain, Opens::Page),
        ("Log", "256 lines", Tone::Muted, Opens::Page),
        ("Release notes", "", Tone::Muted, Opens::Page),
        ("Pending titles", "2", Tone::Warn, Opens::Nothing),
        ("Reboot", "", Tone::Plain, Opens::Nothing),
        ("Power off", "", Tone::Plain, Opens::Nothing),
    ];
    menu("System", &format!("{} 0.3.0", ui::lang::app::NAME), false, &rows, (0, 0, 6))
}

/// The date format, a list that opens as a picker.
fn settings_top() -> TopScreen {
    settings::card(SettingHelp {
        group: own("Console"),
        name: own("Date format"),
        preview: dates::full_in(dates::TODAY, DateFormat::DayMonthNameYear),
        is_path: false,
        default: Some(own("MM/DD/YYYY")),
        needs: None,
        last: None,
        note: None,
    })
}

/// The system page under a bar with `date` and `clock`.
fn with_status(
    (date, clock): (&str, &str),
    battery: Option<u8>,
    is_charging: bool,
    has_nand_access: bool,
) -> TopScreen {
    let bar = Status {
        date: own(date),
        clock: own(clock),
        battery,
        is_charging,
        is_debug: !is_charging,
        has_nand_access,
        ..status()
    };
    TopScreen { status: Status { version: own("0.25.25"), ..bar }, ..system_top() }
}

/// The bottom line while a value list is open.
fn picking(screen: TopScreen) -> TopScreen {
    TopScreen { hints: hints(&[(&[Key::A], "Select"), (&[Key::B], "Back")]), ..screen }
}

fn home_off_top() -> TopScreen {
    let mut top_screen = home_top();
    top_screen.status = Status { battery: Some(12), is_charging: false, wifi: 1, ..status() };
    top_screen.hints =
        hints(&[(&[Key::A], "Start"), (&[Key::X], "QR"), (&[Key::Select], "Screens off"), (&[Key::Start], "Exit")]);
    if let Top::Home(h) = &mut top_screen.body {
        *h = Home {
            serve: Serve::Off,
            note: own("Stopped"),
            address: text(Label::HomeNotServing),
            second: String::new(),
            pin: None,
            nand_pin: None,
            clock: None,
            nand_clock: None,
            facts: home_facts(["0:12", "0", "0 B", "0 B", "--"]),
            log: log::lines(&[("14:05:40", Label::LogServerStopped, &["stopped"], Tone::Plain)]).into(),
        };
    }
    top_screen
}

pub use self::catalog::{bottoms, tops};
