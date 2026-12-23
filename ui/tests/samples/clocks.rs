//! The Clocks samples: the page, its prompts, the editor.

use ui::model::{
    Bottom, BottomScreen, ClockPage, Fact, Key, List, Menu, MenuRow, Opens, Picker, Place, Readings, Sheet,
    SheetButton, SheetField, Status, Tab, Tone, Top, TopScreen,
};
use ui::screens::PICKER_WINDOW;

use super::{dates, own, status, top};

const MINUS: &str = "\u{2212}";
/// The zones in mid-July, west to east, with their offsets.
const ZONES: [(&str, i16); 61] = [
    ("", -720),
    ("", -660),
    ("Honolulu", -600),
    ("", -570),
    ("", -540),
    ("Anchorage", -480),
    ("", -480),
    ("Los Angeles", -420),
    ("Phoenix", -420),
    ("Denver", -360),
    ("Mexico City", -360),
    ("Chicago", -300),
    ("Bogotá", -300),
    ("New York", -240),
    ("", -240),
    ("", -210),
    ("Halifax", -180),
    ("São Paulo", -180),
    ("St. John's", -150),
    ("", -150),
    ("", -120),
    ("", -60),
    ("Reykjavik", 0),
    ("London", 60),
    ("Lagos", 60),
    ("Berlin", 120),
    ("Paris", 120),
    ("Madrid", 120),
    ("Johannesburg", 120),
    ("", 120),
    ("Athens", 180),
    ("Moscow", 180),
    ("Istanbul", 180),
    ("Tehran", 210),
    ("Dubai", 240),
    ("", 270),
    ("Karachi", 300),
    ("Mumbai", 330),
    ("Kathmandu", 345),
    ("", 360),
    ("", 390),
    ("Bangkok", 420),
    ("Beijing", 480),
    ("Singapore", 480),
    ("Perth", 480),
    ("", 525),
    ("Tokyo", 540),
    ("Seoul", 540),
    ("Adelaide", 570),
    ("Darwin", 570),
    ("Brisbane", 600),
    ("Sydney", 600),
    ("Melbourne", 600),
    ("", 630),
    ("", 660),
    ("Auckland", 720),
    ("", 720),
    ("", 765),
    ("", 780),
    ("", 825),
    ("", 840),
];
/// Berlin, set, in summer time.
const BERLIN: usize = 25;
/// The plain +02:00 a first check guessed.
const GUESSED: usize = 29;
/// Tokyo, a place without a rule.
const TOKYO: usize = 46;

fn zone_text(minutes: i16) -> String {
    let sign = if minutes < 0 { MINUS } else { "+" };
    let all = minutes.unsigned_abs();
    format!("UTC{sign}{:02}:{:02}", all / 60, all % 60)
}

/// A zone as the page words it.
fn zone_name((place, minutes): (&str, i16)) -> String {
    if place.is_empty() { zone_text(minutes) } else { format!("{place} \u{b7} {}", zone_text(minutes)) }
}

/// Zones open on Berlin, the set one, `drift` pixels on.
fn zone_list(drift: i32) -> Picker {
    let mut place = Place::at(BERLIN, ZONES.len(), PICKER_WINDOW);
    place.scroll(Some(place.offset() + drift), ZONES.len(), PICKER_WINDOW);
    Picker {
        title: own("Time zone"),
        options: ZONES.map(zone_name).to_vec(),
        selected: Some(BERLIN),
        default: Some(GUESSED),
        cursor: place.cursor(),
        offset: place.offset(),
        samples: Vec::new(),
    }
}

/// The page with the zones open.
fn zone_page(drift: i32) -> BottomScreen {
    let mut screen = page("pool.ntp.org", &zone_name(ZONES[BERLIN]), 1, None);
    if let Bottom::Clocks(clocks) = &mut screen.body {
        clocks.menu.picker = Some(zone_list(drift));
    }
    screen
}

fn fact(label: &str, value: &str, tone: Tone) -> Fact {
    Fact { label: own(label), value: own(value), tone, mark: None }
}

/// The page's facts; `network` holds network time, drift and check.
fn readings(clocks: [&str; 3], network: Option<[&str; 3]>) -> Readings {
    let (clocks, network) = (clocks.map(dates::with), network.map(|checked| checked.map(dates::with)));
    let offset_tone = if clocks[2] == "+0:00:00" { Tone::Plain } else { Tone::Warn };
    let has_network = network.is_some();
    let tone = |good: Tone| if has_network { good } else { Tone::Muted };
    let [time, drift, checked] = network.unwrap_or_else(|| ["--", "--", "Never"].map(own));
    Readings {
        title: own("Clocks"),
        rows: vec![
            fact("System time", &clocks[0], Tone::Plain),
            fact("Hardware clock", &clocks[1], Tone::Plain),
            fact("User offset", &clocks[2], offset_tone),
            fact("Network time", &time, tone(Tone::Good)),
            fact("System time is", &drift, tone(Tone::Plain)),
            fact("Checked", &checked, tone(Tone::Plain)),
        ],
    }
}

fn clocks_top(body: Readings) -> TopScreen {
    clocks_hinted(body, &[(&[Key::A], "Choose"), (&[Key::B], "Back")])
}

fn clocks_hinted(body: Readings, list: &[(&[Key], &str)]) -> TopScreen {
    let screen = top(Top::Readings(body), list);
    TopScreen { status: Status { is_debug: true, ..status() }, ..screen }
}

const BOARD: [&str; 3] = ["{2026-11-26}, 14:05:12", "{2026-11-26}, 12:05:09", "+2:00:03"];
const SYNCED: [&str; 3] = ["{2026-11-26}, 14:05:14", "{2026-11-26}, 14:05:14", "+0:00:00"];
const CHECKED: [&str; 3] = ["{2026-11-26}, 14:05:14", "2 s behind", "14:05:10 · pool.ntp.org"];

/// The menu; `check` is the first row's value.
fn page(check: &str, zone: &str, cursor: usize, sheet: Option<Sheet>) -> BottomScreen {
    let row = |name: &str, value: &str, tone: Tone, opens: Opens| MenuRow {
        name: own(name),
        value: own(value),
        note: String::new(),
        tone,
        opens,
        is_enabled: true,
    };
    let rows = vec![
        row("Check network time", check, Tone::Muted, Opens::Nothing),
        row("Time zone", zone, Tone::Accent, Opens::List),
        row("User offset", "", Tone::Muted, Opens::Page),
        row("Set system time", "", Tone::Muted, Opens::Page),
        row("Set hardware clock", "", Tone::Muted, Opens::Page),
        row("Sync clocks", "", Tone::Muted, Opens::Page),
    ];
    let menu = Menu {
        title: own("Clocks"),
        note: String::new(),
        has_back: true,
        rows: List { rows, cursor: Some(cursor), first: 0, total: 6 },
        shift: 0,
        actions: Vec::new(),
        header: None,
        picker: None,
    };
    BottomScreen {
        tab: Tab::System,
        body: Bottom::Clocks(ClockPage { menu, sheet }),
        prompt: None,
        flow: None,
        held: None,
    }
}

fn button(key: Key, label: &str, note: &str, is_primary: bool) -> SheetButton {
    SheetButton { key, label: own(label), note: own(note), is_primary }
}

fn go_back() -> SheetButton {
    button(Key::B, "Go back", "", false)
}

/// Set system time or hardware clock: the change.
fn set_sheet(title: &str, change: (&str, &str)) -> Sheet {
    Sheet {
        title: own(title),
        fields: Vec::new(),
        field: 0,
        rows: vec![fact(change.0, change.1, Tone::Plain)],
        buttons: vec![vec![go_back(), button(Key::Y, "Set", "", true)]],
    }
}

fn system_sheet() -> Sheet {
    set_sheet("Set system time?", ("System time", "14:05:12 → 14:05:14"))
}

fn hardware_sheet() -> Sheet {
    set_sheet("Set hardware clock?", ("Hardware clock", "12:05:09 → 14:05:14"))
}

fn sync_sheet() -> Sheet {
    Sheet {
        title: own("Sync clocks to?"),
        fields: Vec::new(),
        field: 0,
        rows: vec![fact("System time", "14:05:12", Tone::Plain), fact("Hardware clock", "12:05:09", Tone::Plain)],
        buttons: vec![
            vec![button(Key::X, "Hardware clock", "", false), button(Key::Y, "System time", "", true)],
            vec![go_back()],
        ],
    }
}

/// The editor on `field`, with sign, hours, minutes and seconds.
fn offset_sheet(values: [&str; 4], field: usize, change: &str) -> Sheet {
    let units = ["", "h", "m", "s"];
    Sheet {
        title: own("User offset"),
        fields: values
            .iter()
            .zip(units)
            .map(|(value, unit)| SheetField { value: own(value), unit: own(unit) })
            .collect(),
        field,
        rows: vec![fact("System time", change, Tone::Plain)],
        buttons: vec![vec![go_back(), button(Key::Y, "Set", "", true)]],
    }
}

/// The widest: 12-hour times and a long offset.
fn widest_sheet() -> Sheet {
    set_sheet("Set hardware clock?", ("Hardware clock", "12:05:09 PM → 11:59:59 PM"))
}

/// The readings, with a prompt's own A and B.
fn prompted(list: &[(&[Key], &str)]) -> TopScreen {
    clocks_hinted(readings(BOARD, Some(CHECKED)), list)
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    // A year behind, with a year's offset: both clocks wrong.
    let wide = readings(
        ["{2025-12-31}, 11:59:58 PM", "{2024-12-31}, 11:59:58 PM", "+8760:00:00"],
        Some(["{2026-12-31}, 11:59:59 PM", "8760:00:01 behind", "11:59:58 PM · pool.ntp.org"]),
    );
    vec![
        ("clocks", clocks_top(readings(BOARD, Some(CHECKED)))),
        ("clocks-before", clocks_top(readings(BOARD, None))),
        (
            "clocks-synced",
            clocks_top(readings(SYNCED, Some(["{2026-11-26}, 14:05:14", "On time", "14:05:14 · pool.ntp.org"]))),
        ),
        ("clocks-wide", clocks_top(wide)),
        ("clocks-system", prompted(&[(&[Key::B], "Go back")])),
        ("clocks-hardware", prompted(&[(&[Key::B], "Go back")])),
        ("clocks-sync", prompted(&[(&[Key::B], "Go back")])),
        ("clocks-offset", prompted(&[(&[Key::B], "Go back")])),
        ("clocks-zone-list", prompted(&[(&[Key::A], "Select"), (&[Key::B], "Back")])),
    ]
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let board = |sheet: Option<Sheet>, cursor: usize| page("pool.ntp.org", "UTC+01:00", cursor, sheet);
    let zoned = |zone| page("pool.ntp.org", &zone_name(zone), 1, None);
    vec![
        ("clocks", board(None, 0)),
        ("clocks-before", page("pool.ntp.org", "--", 0, None)),
        ("clocks-checking", page("Checking", "UTC+01:00", 0, None)),
        ("clocks-zone", page("pool.ntp.org", &format!("UTC{MINUS}12:00"), 1, None)),
        ("clocks-zone-summer", zoned(ZONES[BERLIN])),
        ("clocks-zone-plain", zoned(ZONES[TOKYO])),
        ("clocks-zone-widest", zoned(("Johannesburg", 120))),
        ("clocks-system", board(Some(system_sheet()), 3)),
        ("clocks-hardware", board(Some(hardware_sheet()), 4)),
        ("clocks-sync", board(Some(sync_sheet()), 5)),
        ("clocks-offset", board(Some(offset_sheet(["+", "03", "00", "03"], 1, "14:05:12 → 15:05:12")), 2)),
        (
            "clocks-offset-wide",
            board(Some(offset_sheet([MINUS, "99999", "59", "59"], 3, "12:05:12 PM → 11:05:13 AM")), 2),
        ),
        ("clocks-wide", board(Some(widest_sheet()), 4)),
        ("clocks-zone-list", zone_page(0)),
        // Mid-glide: part rows at the card's edges.
        ("clocks-zone-list-gliding", zone_page(9)),
    ]
}
