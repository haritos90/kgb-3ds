//! The server on the first tab, in each state.

use std::net::Ipv4Addr;

use ui::lang::Label;
use ui::model::controls::home;
use ui::model::{
    AllSpeed, BottomScreen, Command, Device, Home, Key, Line, Pair, PinClock, Plaque, Prompt, Serve, Status, Tone, Top,
    TopScreen, WebAccess,
};

use super::texts::{capital, fill, text};
use super::{MB, history, jobs, links, own, status, top};

/// One device: name, received, sent and whether active.
type Row = (&'static str, &'static str, &'static str, bool);

const NAMED: [Row; 2] = [("Desk-Laptop", "1.9 GB", "12 MB", true), ("Spare-Phone", "2 KB", "96 KB", true)];
const MANY: [Row; 5] = [
    ("Desk-Laptop", "1.9 GB", "12 MB", true),
    ("Guest Phone 15 Pro Max", "48 MB", "3.1 GB", true),
    ("192.168.1.31", "2 KB", "96 KB", false),
    ("Office PC", "310 MB", "0 B", false),
    ("192.168.1.52", "5.2 MB", "820 KB", false),
];
const WIDEST: [Row; 3] = [
    ("Spare Laptop With Very Long Device Name", "1,023.9 MB", "1,023.9 MB", true),
    ("255.255.255.255", "999.9 MB", "999.9 MB", true),
    ("Living room TV", "2 KB", "96 KB", false),
];
/// Three that gave no name, with common amounts.
const NAMELESS: [Row; 3] = [
    ("192.168.1.20", "2.7 GB", "114.4 MB", true),
    ("192.168.1.21", "114.4 MB", "512.0 KB", true),
    ("192.168.1.122", "310.5 MB", "12.1 MB", false),
];
/// The other address when the large one is a name.
const SECOND: &str = "http://192.168.1.168";
const PERIOD: u8 = 30;

fn devices(rows: &[Row]) -> Vec<Device> {
    let device = |(name, received, sent, is_active): &Row| Device {
        name: own(name),
        is_named: name.parse::<Ipv4Addr>().is_err(),
        received: own(received),
        sent: own(sent),
        is_active: *is_active,
    };
    rows.iter().map(device).collect()
}

/// The card's facts under the app's labels.
fn facts(values: [&str; 5]) -> Vec<Pair> {
    let labels = [Label::HomeReceived, Label::FactSent, Label::FactSdFree, Label::FactNandFree, Label::FactUptime];
    labels.into_iter().zip(values).map(|(label, value)| Pair::new(text(label), value)).collect()
}

fn plaque(label: Label, value: &str) -> Plaque {
    Plaque { fact: Pair::new(text(label), value), is_warning: false }
}

fn warning(label: Label, value: &str) -> Plaque {
    Plaque { is_warning: true, ..plaque(label, value) }
}

/// When the LCDs go dark, the network, and the port.
fn values(dark: &str, network: &str) -> Vec<Plaque> {
    let port = text(Label::HomeBonjour);
    vec![
        plaque(Label::HomeScreensOffIn, dark),
        plaque(Label::GaugeWifi, network),
        plaque(Label::HomePortFact, &format!("80 · {port}")),
    ]
}

fn clock(left: u8) -> PinClock {
    PinClock { left, period: PERIOD }
}

fn screen(home: Home) -> TopScreen {
    TopScreen {
        status: Status { has_nand_access: true, ..status() },
        ..top(Top::Home(Box::new(home)), &[(&[Key::B], "Stop")])
    }
}

/// Serving, both PINs on, nothing running.
pub(super) fn idle_top() -> TopScreen {
    screen(Home {
        serve: Serve::On,
        note: String::new(),
        address: own("http://kgb.local"),
        second: own(SECOND),
        pin: Some(own("482913")),
        nand_pin: Some(own("246810")),
        clock: Some(clock(18)),
        nand_clock: Some(clock(24)),
        facts: facts(["3.2 GB", "114.4 MB", "76.4 GB", "512.3 MB", "1:02:13"]),
        devices: devices(&NAMED),
        speed: AllSpeed::default(),
        values: values("4:12", "Harbor"),
    })
}

/// The idle screen with `change` made to its server.
fn with(change: impl FnOnce(&mut Home)) -> TopScreen {
    let mut screen = idle_top();
    if let Top::Home(home) = &mut screen.body {
        change(home);
    }
    screen
}

/// An install and what it moves.
pub(super) fn busy_top() -> TopScreen {
    let top = with(|home| {
        let history = history((4.1 * MB) as u32);
        home.speed = AllSpeed { now: jobs::RATE as u64, peak: (4.1 * MB) as u64, history };
    });
    let hints = vec![
        ui::model::Hint::new(vec![Key::B], text(Label::ControlStop)),
        ui::model::Hint::new(vec![Key::A], text(Label::ControlOptions)),
    ];
    TopScreen { hints, ..top }
}

/// Stopped: every fact and both PINs keep their places.
fn off_top() -> TopScreen {
    let mut screen = with(|home| {
        (home.serve, home.note) = (Serve::Off, own("Stopped"));
        (home.address, home.second) = (text(Label::HomeNotServing), String::new());
        (home.devices, home.facts) = (Vec::new(), facts(["0 B", "0 B", "76.4 GB", "512.3 MB", "0:12"]));
    });
    screen.hints = vec![ui::model::Hint::new(vec![Key::B], text(Label::ControlStart))];
    screen
}

/// Not serving yet, and why.
fn held_back(serve: Serve, note: &str) -> TopScreen {
    let mut screen = off_top();
    screen.hints = vec![ui::model::Hint::new(vec![Key::B], text(Label::ControlStop))];
    if let Top::Home(home) = &mut screen.body {
        (home.serve, home.note) = (serve, own(note));
    }
    screen
}

fn offline_top() -> TopScreen {
    let mut screen = held_back(Serve::Waiting, &capital(Label::NoteWaitingForWifi));
    screen.status.wifi = 0;
    if let Top::Home(home) = &mut screen.body {
        home.values[1] = warning(Label::GaugeWifi, &text(Label::HomeNotConnected));
    }
    screen
}

/// NAND access off: its PIN's row stays empty.
fn nand_off_top() -> TopScreen {
    let screen = with(|home| (home.nand_pin, home.nand_clock) = (None, None));
    TopScreen { status: status(), ..screen }
}

/// PIN off: the bar warns, the row says so.
fn pin_off_top() -> TopScreen {
    let screen = with(|home| (home.pin, home.clock) = (None, None));
    TopScreen { status: Status { web: WebAccess::Open, ..screen.status.clone() }, ..screen }
}

fn both_off_top() -> TopScreen {
    let screen = with(|home| (home.pin, home.clock, home.nand_pin, home.nand_clock) = (None, None, None, None));
    TopScreen { status: Status { web: WebAccess::Open, ..status() }, ..screen }
}

/// Both PINs in their last seconds.
fn ending_top() -> TopScreen {
    with(|home| (home.clock, home.nand_clock) = (Some(clock(4)), Some(clock(2))))
}

/// PINs on, no digits drawn yet.
fn no_pins_yet_top() -> TopScreen {
    with(|home| {
        (home.pin, home.nand_pin) = (Some(own("--")), Some(own("--")));
        (home.clock, home.nand_clock) = (None, None);
    })
}

/// The name is not announced: the address stands large.
fn no_name_top() -> TopScreen {
    with(|home| {
        (home.address, home.second) = (own("http://192.168.1.168:8080"), text(Label::HomeBonjourStarting));
        home.values[2] = plaque(Label::HomePortFact, "8080");
    })
}

fn sign_in_top() -> TopScreen {
    with(|home| {
        let refused = fill(Label::HomeRefusedFrom, &["3", "192.168.1.44"]);
        home.values.push(warning(Label::HomeRefused, &refused));
    })
}

/// The web page off, the LCDs never dark.
fn page_off_top() -> TopScreen {
    with(|home| {
        home.values = values(&text(Label::SettingNever), "Harbor");
        home.values[0] = plaque(home::SCREENS_OFF.label, &text(Label::SettingNever));
        home.values.push(plaque(Label::HomeWebPage, &text(Label::ValueOff)));
    })
}

/// The LCDs dark already, as a watching page sees it.
fn dark_top() -> TopScreen {
    with(|home| home.values[0] = plaque(home::SCREENS_OFF.label, &text(Label::HomeDarkNow)))
}

fn with_devices(rows: &[Row]) -> TopScreen {
    with(|home| home.devices = devices(rows))
}

/// The longest addresses, facts, names and values.
fn widest_top() -> TopScreen {
    with(|home| {
        (home.address, home.second) = (own("http://255.255.255.254:8080"), own("http://255.255.255.254:8080"));
        home.facts = facts(["1,023.9 MB", "1,023.9 MB", "1,023.9 GB", "1,023.9 MB", "99:59:59"]);
        home.devices = devices(&WIDEST);
        let fastest = (99.9 * MB) as u32;
        home.speed = AllSpeed { now: fastest.into(), peak: fastest.into(), history: history(fastest) };
        home.values = values("15:00", "A network name of 32 letters ....");
        let refused = fill(Label::HomeRefusedFrom, &["99", "255.255.255.255"]);
        home.values.push(warning(Label::HomeRefused, &refused));
    })
}

/// B on Stop while devices transfer.
fn stop_prompt() -> Prompt {
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: own("Stop the server?"),
        name: String::new(),
        lines: vec![Line::new(own("2 transfers running"), Tone::Warn)],
        cancel: Command::new(Key::B, own("Cancel")),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: None,
        icon: None,
        confirm: Some(Command::new(Key::Y, own("Stop"))),
        is_dangerous: true,
        hint: String::new(),
    }
}

fn asked(prompt: Prompt) -> BottomScreen {
    BottomScreen { prompt: Some(prompt.into()), ..jobs::tab(&jobs::busy(), Some(0)) }
}

pub(super) fn bottom() -> BottomScreen {
    jobs::idle()
}

/// The touch screen of a server that is off.
pub(super) fn off_bottom() -> BottomScreen {
    BottomScreen { flow: None, ..jobs::with(bottom(), |tab| (tab.stops_server, tab.is_serving) = (false, false)) }
}

/// Not serving, though Stop is what the button does.
fn held_back_bottom(is_online: bool) -> BottomScreen {
    BottomScreen { flow: None, ..jobs::with(bottom(), |tab| (tab.is_online, tab.is_serving) = (is_online, false)) }
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let done = || TopScreen { hints: busy_top().hints, ..idle_top() };
    let states = vec![
        ("home", idle_top()),
        ("home-off", off_top()),
        ("home-restarting", held_back(Serve::Off, &capital(Label::NoteRestarting))),
        ("home-start-failed", held_back(Serve::Off, "Start failed: not enough space on the SD card")),
        ("home-offline", offline_top()),
        ("home-nand-off", nand_off_top()),
        ("home-pin-off", pin_off_top()),
        ("home-both-off", both_off_top()),
        ("home-pins-ending", ending_top()),
        ("home-no-pins-yet", no_pins_yet_top()),
        ("home-no-name", no_name_top()),
        ("home-sign-in", sign_in_top()),
        ("home-page-off", page_off_top()),
        ("home-no-device", with_devices(&[])),
        ("home-one", with_devices(&MANY[..1])),
        ("home-three", with_devices(&MANY[..3])),
        ("home-five", with_devices(&MANY)),
        ("home-nameless", with_devices(&NAMELESS)),
        ("home-dark", dark_top()),
        ("home-widest", widest_top()),
        ("home-stop-ask", links::asking_top(&[(Key::B, Label::ButtonCancel)])),
    ];
    let running = ["home-installing", "home-waiting", "home-odd", "home-items", "home-paused", "home-unfinished"];
    let running = running.into_iter().chain(["home-long", "home-figures", "home-scan", "home-planned"]);
    let over = ["home-failed", "home-done", "home-installs", "home-long-failed", "home-kinds-end", "home-warned"];
    let over = over.into_iter().chain(["home-undoable", "home-cancelled"]);
    let still = ["home-kinds", "home-empty"].into_iter().map(|name| (name, idle_top()));
    states
        .into_iter()
        .chain(running.map(|name| (name, busy_top())))
        .chain(over.map(|name| (name, done())))
        .chain(still)
        .chain(links::tops())
        .collect()
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let states = vec![
        ("home", bottom()),
        ("home-off", off_bottom()),
        ("home-restarting", held_back_bottom(true)),
        ("home-start-failed", held_back_bottom(true)),
        ("home-offline", held_back_bottom(false)),
        ("home-stop-ask", asked(stop_prompt())),
    ];
    let same = [
        "home-nand-off",
        "home-pin-off",
        "home-both-off",
        "home-pins-ending",
        "home-no-pins-yet",
        "home-no-name",
        "home-sign-in",
        "home-page-off",
        "home-no-device",
        "home-one",
        "home-three",
        "home-five",
        "home-nameless",
        "home-dark",
        "home-widest",
    ];
    states.into_iter().chain(same.map(|name| (name, bottom()))).chain(jobs::bottoms()).chain(links::bottoms()).collect()
}
