//! The Home samples: devices with and without names.

use ui::lang::Label;
use ui::model::{
    Bottom, BottomScreen, Choice, Command, Device, Hint, HomeControls, Key, Line, PinClock, Prompt, Serve, Tab, Tone,
    Top, TopScreen,
};

use super::texts::{self, capital, fill, text};
use super::{hints, home_facts, home_off_top, home_top, log, own};

/// One device: name, address, received, sent and whether active.
type Row = (&'static str, &'static str, &'static str, &'static str, bool);

/// The server's detail, joined as the app joins it.
fn detail(port: &str) -> String {
    texts::language()
        .join(Label::DetailPair, &[fill(Label::HomePort, &[port]), text(Label::HomeWebPage), text(Label::HomeBonjour)])
}

fn screen(list: &[Row]) -> BottomScreen {
    let device = |(name, address, received, sent, is_active): Row| Device {
        address: own(address),
        name: own(name),
        received: own(received),
        sent: own(sent),
        is_active,
    };
    let body = HomeControls {
        is_serving: true,
        stops_server: true,
        detail: detail("80"),
        detail_tone: Tone::Muted,
        is_online: true,
        model: own("New 3DS XL"),
        devices: list.iter().copied().map(device).collect(),
    };
    BottomScreen { tab: Tab::Home, body: Bottom::Home(body), prompt: None, flow: None, held: None }
}

const NAMED: [Row; 2] =
    [("Desk-Laptop", "192.168.1.20", "1.9 GB", "12 MB", true), ("", "192.168.1.31", "2 KB", "96 KB", false)];
const LONG: [Row; 2] = [
    ("Spare Laptop With Very Long Device Name", "192.168.1.20", "1.9 GB", "12 MB", true),
    ("Living room TV", "192.168.1.131", "48 MB", "3.1 GB", false),
];
/// The widest amounts, long name and address.
const WIDEST: [Row; 3] = [
    ("Spare Laptop With Very Long Device Name", "255.255.255.254", "999.9 MB", "999.9 MB", true),
    ("", "255.255.255.255", "999.9 MB", "999.9 MB", true),
    ("Living room TV", "192.168.1.131", "2 KB", "96 KB", false),
];

/// The router names itself; its clients stay nameless.
const ROUTER: [Row; 3] = [
    ("router", "192.168.1.1", "0 B", "4 KB", false),
    ("Desk-Laptop", "192.168.1.20", "1.9 GB", "12 MB", true),
    ("", "192.168.1.31", "2 KB", "96 KB", false),
];

pub fn bottom() -> BottomScreen {
    screen(&[("", "192.168.1.20", "1.9 GB", "12 MB", true), ("", "192.168.1.31", "2 KB", "96 KB", false)])
}

/// The widest facts and the longest addresses.
fn widest_top() -> TopScreen {
    let mut screen = home_top();
    if let Top::Home(home) = &mut screen.body {
        home.facts = home_facts(["99:59:59", "99", "1023.9 MB", "1023.9 MB", "999.9 GB"]);
        (home.address, home.second) = (own("http://kgb-2.local:8080"), own("http://255.255.255.254:8080"));
    }
    screen
}

/// Without the system's random numbers the server stays off.
const REFUSED: &str = "Start refused: no random numbers";
/// A failed start names its cause.
const START_FAILED: &str = "Start failed: not enough space";

/// A start with the PIN on, then wrong PINs.
fn sign_in_top() -> TopScreen {
    let mut screen = home_top();
    if let Top::Home(home) = &mut screen.body {
        let lines: [log::Row; 5] = [
            ("14:30:01", Label::LogListening, &["80"], Tone::Plain),
            ("14:30:01", Label::LogSignInHint, &[], Tone::Plain),
            ("14:30:03", Label::LogAuthFailed, &["192.168.1.31", "1"], Tone::Warn),
            ("14:30:09", Label::LogAuthLocked, &["192.168.1.31"], Tone::Warn),
            ("14:30:12", Label::LogAuthSlowed, &[], Tone::Warn),
        ];
        home.log = log::lines(&lines).into();
    }
    screen
}

/// A start's lines with everything on.
fn start_top() -> TopScreen {
    let mut screen = home_top();
    if let Top::Home(home) = &mut screen.body {
        let lines: [log::Row; 8] = [
            ("14:30:01", Label::LogAppUpdated, &["0.29.15", "0.30.0"], Tone::Good),
            ("14:30:02", Label::LogWifiConnected, &["A network name of 32 letters ...."], Tone::Plain),
            ("14:30:02", Label::LogListening, &["8080"], Tone::Plain),
            ("14:30:02", Label::LogSignInHint, &[], Tone::Plain),
            ("14:30:02", Label::LogDebugStated, &[], Tone::Warn),
            ("14:30:02", Label::LogNandAccessStated, &[], Tone::Warn),
            ("14:30:02", Label::LogScreensOffAfter, &["15 min"], Tone::Plain),
            ("14:30:12", Label::LogAppAvailable, &["0.30.1"], Tone::Good),
        ];
        home.log = log::lines(&lines).into();
    }
    screen
}

fn refused_top(note: &str) -> TopScreen {
    let mut screen = home_off_top();
    screen.hints = hints(&[(&[Key::A], "Stop"), (&[Key::Select], "Screens off"), (&[Key::Start], "Exit")]);
    if let Top::Home(home) = &mut screen.body {
        home.note = own(note);
        let line = ("14:05:40", Label::LogPasswordNotMade, &["no random numbers from the console"][..], Tone::Bad);
        home.log = log::lines(&[line]).into();
    }
    screen
}

fn refused_bottom(note: &str) -> BottomScreen {
    let mut screen = home_off_bottom();
    if let Bottom::Home(home) = &mut screen.body {
        home.stops_server = true;
        home.detail = own(note);
    }
    screen
}

/// A on Stop while devices transfer.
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

/// A Link prompt: title, name, lines and keys.
fn link_prompt(title: &str, name: &str, lines: Vec<Line>, keys: (Option<String>, Option<String>, String)) -> Prompt {
    let (confirm, alternative, cancel) = keys;
    Prompt {
        title_warning: None,
        subtitle: String::new(),
        title: own(title),
        name: own(name),
        lines,
        cancel: Command::new(Key::B, cancel),
        facts: Vec::new(),
        choices: Vec::new(),
        cursor: 0,
        alternative: alternative.map(|label| Command::new(Key::X, label)),
        icon: None,
        confirm: confirm.map(|label| Command::new(Key::Y, label)),
        is_dangerous: false,
        hint: String::new(),
    }
}

/// Hosts of links: short, long, and an address.
const HOST: &str = "files.example.com";
const LONG_HOST: &str = "downloads.eu-west-mirror-number-seven.cdn.files.example.com";
const ADDRESS: &str = "192.168.1.20";

/// A lone link: its host, then its name.
fn one_link(host: &str) -> Vec<Line> {
    vec![Line::link(host, ""), Line::new(own("lantern-quest.cia"), Tone::Plain)]
}

/// The muted row counting the links left out.
fn and_more(count: usize) -> Line {
    Line::new(fill(Label::HomeAndMore, &[&texts::language().marks().count(count as u64)]), Tone::Muted)
}

/// `count` link rows; past five, four and a count.
fn link_rows(count: usize) -> Vec<Line> {
    let names = ["lantern-quest.cia", "tool.3dsx", "puzzle-pack.cia", "theme-maker.3dsx", "map-viewer.cia"];
    let hosts = [HOST, ADDRESS, LONG_HOST];
    let fits = if count <= names.len() { count } else { names.len() - 1 };
    let rows = (0..fits).map(|i| Line::link(hosts[i % hosts.len()], names[i]));
    let more = (fits < count).then(|| and_more(count - fits));
    rows.chain(more).collect()
}

/// Remote install: scan, type, or kept links.
fn link_chooser(last: Option<Vec<Line>>) -> Prompt {
    let button = |key: Key, label: Label, is_enabled: bool| Choice {
        label: text(label),
        value: String::new(),
        tone: Tone::Plain,
        is_on: false,
        is_enabled,
        key: Some(key),
    };
    let choices = vec![
        button(Key::A, Label::ButtonScanCode, true),
        button(Key::Y, Label::ButtonTypeLink, true),
        button(Key::X, Label::ButtonLastLink, last.is_some()),
    ];
    Prompt {
        choices,
        cancel: Command::new(Key::B, text(Label::ButtonCancel)),
        ..link_prompt(&text(Label::PromptRemoteInstall), "", last.unwrap_or_default(), (None, None, String::new()))
    }
}

/// The question after the keyboard: host and path end.
fn link_question(links: usize, lines: Vec<Line>) -> Prompt {
    let title = match links {
        1 => text(Label::PromptInstallOne),
        many => texts::language().locale().counted(Label::PromptInstallMany, many),
    };
    let keys = (Some(text(Label::ButtonInstall)), None, text(Label::ButtonCancel));
    link_prompt(&title, "", lines, keys)
}

/// A refused line, named as the prompt names it.
fn link_refused(name: &str, cause: Label) -> Prompt {
    let said = |label: Label, tone: Tone| Line::new(capital(label), tone);
    let lines = vec![said(cause, Tone::Plain), said(Label::FixCheckLink, Tone::Muted)];
    let keys = (None, None, text(Label::ButtonBack));
    link_prompt(&text(Label::PromptCannotInstall), name, lines, keys)
}

fn link_screens() -> Vec<(&'static str, BottomScreen)> {
    let over = |prompt: Prompt| BottomScreen { prompt: Some(prompt.into()), ..screen(&NAMED) };
    let kept = vec![Line::link(HOST, "lantern-quest.cia"), and_more(2)];
    vec![
        ("home-link-chooser", over(link_chooser(Some(kept.clone())))),
        ("home-link-chooser-type-lit", over(Prompt { cursor: 1, ..link_chooser(Some(kept)) })),
        ("home-link-chooser-one", over(link_chooser(Some(one_link(LONG_HOST))))),
        ("home-link-chooser-none", over(link_chooser(None))),
        ("home-link-question", over(link_question(1, one_link(HOST)))),
        // The scan samples' code, read.
        ("home-link-question-address", over(link_question(1, one_link(ADDRESS)))),
        ("home-link-question-long", over(link_question(1, one_link(LONG_HOST)))),
        ("home-link-question-3", over(link_question(3, link_rows(3)))),
        ("home-link-question-5", over(link_question(5, link_rows(5)))),
        ("home-link-question-many", over(link_question(8, link_rows(8)))),
        (
            "home-link-refused",
            over(link_refused("ftp://files.example.com/lantern-quest.cia", Label::ErrorLinkUnsupported)),
        ),
        // Plain words in a code get a scheme in front.
        (
            "home-link-refused-words",
            over(link_refused("http://Meet at the north gate at noon", Label::ErrorLinkInvalid)),
        ),
        (
            "home-link-refused-credentials",
            over(link_refused("https://files.example.com/lantern-quest.cia", Label::ErrorLinkCredentials)),
        ),
    ]
}

/// Home under a question: its keys on the key line.
fn asking_top(keys: &[(Key, Label)]) -> TopScreen {
    let hints = keys.iter().map(|(key, label)| Hint::new(vec![*key], text(*label))).collect();
    TopScreen { hints, ..home_top() }
}

/// Home's tops under the chooser, a question and a refusal.
fn link_tops() -> [(&'static str, TopScreen); 5] {
    // The chooser's buttons show their keys: A and B only.
    let chooser = [(Key::B, Label::ButtonCancel), (Key::A, Label::ButtonSelect)];
    let question = [(Key::B, Label::ButtonCancel)];
    [
        ("home-link-chooser", asking_top(&chooser)),
        ("home-link-chooser-type-lit", asking_top(&chooser)),
        ("home-link-chooser-none", asking_top(&chooser)),
        ("home-link-question-address", asking_top(&question)),
        ("home-link-refused-words", asking_top(&[(Key::B, Label::ButtonBack)])),
    ]
}

fn stop_top() -> TopScreen {
    let hints = vec![Hint::new(vec![Key::B], own("Cancel"))];
    TopScreen { hints, ..home_top() }
}

/// Home with both the page PIN and NAND PIN.
fn both_pins_top() -> TopScreen {
    let mut screen = home_top();
    screen.status = ui::model::Status { is_debug: true, has_nand_access: true, ..screen.status };
    if let Top::Home(home) = &mut screen.body {
        home.pin = Some(own("482913"));
        // Both turn in the same second.
        (home.nand_pin, home.nand_clock) = (Some(own("246810")), home.clock);
        let lines: [log::Row; 7] = [
            ("14:30:01", Label::LogWifiConnected, &["Home"], Tone::Plain),
            ("14:30:02", Label::LogListening, &["80"], Tone::Plain),
            ("14:30:02", Label::LogSignInHint, &[], Tone::Plain),
            ("14:30:02", Label::LogDebugStated, &[], Tone::Warn),
            ("14:30:02", Label::LogNandAccessStated, &[], Tone::Warn),
            ("14:30:02", Label::LogNandPin, &["246 810"], Tone::Warn),
            ("14:30:02", Label::LogScreensOffAfter, &["5 min"], Tone::Plain),
        ];
        home.log = log::lines(&lines).into();
    }
    screen
}

/// Home with page PIN off and NAND access on.
fn nand_pin_only_top() -> TopScreen {
    let mut screen = home_top();
    screen.status =
        ui::model::Status { is_debug: true, has_nand_access: true, web: ui::model::WebAccess::Open, ..screen.status };
    if let Top::Home(home) = &mut screen.body {
        (home.pin, home.clock) = (None, None);
        (home.nand_pin, home.nand_clock) = (Some(own("246810")), Some(PinClock { left: 4, period: 30 }));
        let lines: [log::Row; 5] = [
            ("14:30:01", Label::LogWifiConnected, &["Home"], Tone::Plain),
            ("14:30:02", Label::LogListening, &["80"], Tone::Plain),
            ("14:30:02", Label::LogDebugOn, &[], Tone::Warn),
            ("14:30:05", Label::LogNandAccessOn, &[], Tone::Warn),
            ("14:30:05", Label::LogNandPin, &["246 810"], Tone::Warn),
        ];
        home.log = log::lines(&lines).into();
    }
    screen
}

/// Home before either PIN is drawn.
fn no_pins_yet_top() -> TopScreen {
    let mut screen = both_pins_top();
    if let Top::Home(home) = &mut screen.body {
        (home.pin, home.clock) = (Some(own("--")), None);
        (home.nand_pin, home.nand_clock) = (Some(own("--")), None);
    }
    screen
}

pub fn tops() -> Vec<(&'static str, TopScreen)> {
    let widest = ("home-widest", widest_top());
    let (refused, failed) = (("home-refused", refused_top(REFUSED)), ("home-start-failed", refused_top(START_FAILED)));
    let names = [("home-names", home_top()), ("home-names-long", home_top()), ("home-router", home_top())];
    let asked = [("home-stop-ask", stop_top()), ("home-sign-in", sign_in_top()), ("home-start", start_top())];
    let pins = [
        ("home-both-pins", both_pins_top()),
        ("home-nand-pin-only", nand_pin_only_top()),
        ("home-no-pins-yet", no_pins_yet_top()),
    ];
    let offline = ("home-offline", offline_top());
    names.into_iter().chain([widest, refused, failed, offline]).chain(asked).chain(pins).chain(link_tops()).collect()
}

pub fn bottoms() -> Vec<(&'static str, BottomScreen)> {
    let more: [Row; 5] = [
        ("Desk-Laptop", "192.168.1.20", "1.9 GB", "12 MB", true),
        ("Guest Phone 15 Pro Max", "192.168.1.144", "48 MB", "3.1 GB", true),
        ("", "192.168.1.31", "2 KB", "96 KB", false),
        ("Office PC", "192.168.1.44", "310 MB", "0 B", false),
        ("", "192.168.1.52", "5.2 MB", "820 KB", false),
    ];
    let mut all = vec![
        ("home", bottom()),
        ("home-names", screen(&NAMED)),
        ("home-names-long", screen(&LONG)),
        ("home-router", screen(&ROUTER)),
        ("home-one", screen(&more[..1])),
        ("home-three", screen(&more[..3])),
        ("home-five", screen(&more)),
        ("home-widest", screen(&WIDEST)),
        ("home-refused", refused_bottom(REFUSED)),
        ("home-start-failed", refused_bottom(START_FAILED)),
        ("home-stop-ask", BottomScreen { prompt: Some(stop_prompt().into()), ..screen(&NAMED) }),
        ("home-offline", offline_bottom()),
    ];
    all.extend(link_screens());
    all
}

/// Without Wi-Fi: the server waits, Remote install is dimmed.
fn offline_bottom() -> BottomScreen {
    let mut screen = home_off_bottom();
    if let Bottom::Home(home) = &mut screen.body {
        (home.stops_server, home.is_online, home.detail_tone) = (true, false, Tone::Warn);
        home.detail = capital(Label::NoteWaitingForWifi);
    }
    screen
}

/// The top screen while the server waits for Wi-Fi.
fn offline_top() -> TopScreen {
    let mut screen = home_off_top();
    screen.status.wifi = 0;
    screen.hints = hints(&[(&[Key::A], "Stop"), (&[Key::Select], "Screens off"), (&[Key::Start], "Exit")]);
    if let Top::Home(home) = &mut screen.body {
        (home.serve, home.note) = (Serve::Waiting, capital(Label::NoteWaitingForWifi));
    }
    screen
}

/// The touch screen while the server is off.
pub(super) fn home_off_bottom() -> BottomScreen {
    let body = HomeControls {
        is_serving: false,
        stops_server: false,
        detail: detail("8080"),
        detail_tone: Tone::Muted,
        is_online: true,
        model: own("New 3DS XL"),
        devices: Vec::new(),
    };
    BottomScreen { tab: Tab::Home, body: Bottom::Home(body), prompt: None, flow: None, held: None }
}
