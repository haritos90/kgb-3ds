//! Texts far wider than the screens stay inside their places.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use ui::lang::Label;
use ui::model::*;
use ui::screens::*;

use support::*;

fn long_status() -> Status {
    Status {
        version: long(),
        date: long(),
        clock: long(),
        battery: Some(100),
        is_charging: true,
        wifi: 3,
        is_debug: true,
        has_nand_access: true,
        web: WebAccess::Open,
        marks: None,
    }
}

fn long_hints() -> Vec<Hint> {
    (0..6).map(|_| Hint::new(vec![Key::Select, Key::Start], long())).collect()
}

fn long_tops() -> Vec<Top> {
    let pair = || Pair::new(long(), long());
    vec![
        Top::Home(Home {
            serve: Serve::Waiting,
            note: long(),
            address: long(),
            second: long(),
            pin: Some(long()),
            nand_pin: None,
            clock: Some(PinClock { left: 4, period: 30 }),
            nand_clock: None,
            facts: (0..9).map(|_| pair()).collect(),
            log: vec![
                LogLine {
                    time: String::new(),
                    label: Label::LogServerStopped,
                    values: vec![long()],
                    count: None,
                    tone: Tone::Plain,
                    is_console_only: false,
                },
                LogLine {
                    time: "14:04:01".into(),
                    label: Label::LogListFailed,
                    values: vec![long(), long()],
                    count: None,
                    tone: Tone::Bad,
                    is_console_only: false,
                },
            ]
            .into(),
        }),
        Top::Home(Home {
            serve: Serve::On,
            note: long(),
            address: long(),
            second: long(),
            pin: Some(long()),
            nand_pin: Some(long()),
            clock: Some(PinClock { left: 4, period: 30 }),
            nand_clock: Some(PinClock { left: 4, period: 30 }),
            facts: (0..9).map(|_| pair()).collect(),
            log: vec![LogLine {
                time: "14:04:01".into(),
                label: Label::LogNandPin,
                values: vec![long()],
                count: None,
                tone: Tone::Warn,
                is_console_only: true,
            }]
            .into(),
        }),
        Top::System(
            (0..6)
                .map(|_| Panel::new(&long(), (0..7).map(|_| Gauge::new(&long(), long()).with_level(255)).collect()))
                .collect(),
        ),
        Top::Setting(SettingHelp {
            group: long(),
            name: long(),
            preview: long(),
            is_path: true,
            default: Some(long()),
            needs: Some(long()),
            last: Some(long()),
            note: Some(long()),
        }),
        Top::Debug(DebugInfo {
            tests: (0..4).map(|_| Speed { label: long(), value: long(), unit: long() }).collect(),
            note: long(),
            facts: (0..9).map(|_| pair()).collect(),
        }),
    ]
}

#[test]
fn long_strings_stay_inside_the_top_screen() {
    let statuses =
        [long_status(), Status { marks: Some(StatusMarks::from_percents(Some(88), Some(95))), ..long_status() }];
    for body in long_tops() {
        for status in &statuses {
            let top_screen = TopScreen {
                status: status.clone(),
                body: body.clone(),
                hints: long_hints(),
                has_tabs: true,
                screenshot: None,
                held: None,
            };
            let canvas = top(&top_screen);
            // Gutters around the cards, and the ends of both strips.
            for area in [(0, 18, 8, 204), (392, 18, 8, 204), (0, 18, 400, 6), (0, 218, 400, 4)] {
                assert_plain(&canvas, area, BG);
            }
            for area in [(0, 0, 8, 18), (394, 0, 6, 18), (0, 222, 8, 18), (392, 222, 8, 18)] {
                assert_plain(&canvas, area, BAR);
            }
            if let Top::Home(home) = &top_screen.body {
                let gutter = if home.nand_pin.is_some() { (0, 115, 400, 6) } else { (0, 89, 400, 6) };
                assert_plain(&canvas, gutter, BG);
            }
            if let Top::System(_) = top_screen.body {
                assert_plain(&canvas, (196, 18, 8, 204), BG);
            }
        }
    }
}

#[test]
fn a_long_address_keeps_clear_of_the_numbers() {
    let top_screen = sample_top("home");
    let mut wide = top_screen.clone();
    let Top::Home(h) = &mut wide.body else { panic!() };
    (h.address, h.second, h.note, h.pin) = (long(), long(), long(), Some(long()));
    // The first fact, the other facts, then the log.
    assert_same(&top(&top_screen), &top(&wide), (288, 29, 112, 15));
    assert_same(&top(&top_screen), &top(&wide), (0, 72, 400, 168));
}

#[test]
fn home_shows_the_newest_log_lines() {
    let top_screen = sample_top("home");
    let mut more = top_screen.clone();
    let Top::Home(h) = &mut more.body else { panic!() };
    let kept = h.log[h.log.len() - HOME_LOG_ROWS..].to_vec();
    h.log = (0..20)
        .map(|i| LogLine {
            time: format!("12:00:{i:02}"),
            label: Label::LogQueueCleared,
            values: vec![i.to_string()],
            count: Some(i),
            tone: Tone::Plain,
            is_console_only: false,
        })
        .chain(kept)
        .collect();
    assert_same(&top(&top_screen), &top(&more), (0, 0, 400, 240));
    let mut none = top_screen.clone();
    let Top::Home(h) = &mut none.body else { panic!() };
    h.log = std::sync::Arc::new([]);
    assert_plain(&top(&none), (16, 99, 368, 114), PANEL);
}

#[test]
fn hints_drop_whole_from_the_end() {
    let hint = |label: &str| Hint::new(vec![Key::Select], label.to_string());
    let with = |n: usize| TopScreen { hints: vec![hint("Screens off"); n], ..sample_top("home") };
    let full = top(&with(6));
    let kept = (0..=6).find(|n| top(&with(*n)).pixels() == full.pixels()).unwrap();
    assert!((1..6).contains(&kept), "{kept}");
    assert_same(&full, &top(&with(0)), (310, 222, 90, 18));
    // Without the tab hint there is room for one more.
    let open = |n: usize| TopScreen { has_tabs: false, ..with(n) };
    assert_eq!(top(&open(6)).pixels(), top(&open(kept + 1)).pixels());
    assert_ne!(top(&open(kept + 1)).pixels(), top(&open(kept)).pixels());
}

fn long_menu() -> Menu {
    let row = |i: usize| MenuRow {
        name: long(),
        value: long(),
        note: String::new(),
        tone: if i % 2 == 0 { Tone::Accent } else { Tone::Warn },
        opens: [Opens::Page, Opens::List, Opens::Nothing][i % 3],
        is_enabled: true,
    };
    Menu {
        title: long(),
        note: long(),
        has_back: true,
        rows: List { rows: (0..9).map(row).collect(), cursor: Some(1), first: 0, total: 9 },
        shift: 0,
        actions: vec![
            Command::new(Key::A, long()),
            Command::new(Key::X, long()),
            Command::new(Key::Y, long()),
            Command::new(Key::B, long()),
        ],
        header: Some(Command::new(Key::Select, long())),
        picker: None,
    }
}

fn long_bottoms() -> Vec<Bottom> {
    vec![
        Bottom::Home(HomeControls {
            is_serving: true,
            stops_server: true,
            is_online: true,
            detail: long(),
            detail_tone: Tone::Warn,
            model: long(),
            devices: (0..5)
                .map(|i| Device {
                    address: long(),
                    name: long(),
                    received: long(),
                    sent: long(),
                    is_active: i % 2 == 0,
                })
                .collect(),
        }),
        Bottom::Menu(long_menu()),
        // Part rows and the selected row's pill.
        Bottom::Menu(Menu { actions: Vec::new(), shift: 11, ..long_menu() }),
    ]
}

#[test]
fn long_strings_stay_inside_the_bottom_screen() {
    let quiet = bottom(&sample("system"));
    for body in long_bottoms() {
        let bottom_screen = BottomScreen { tab: Tab::System, body, prompt: None, flow: None, held: None };
        let canvas = bottom(&bottom_screen);
        // Screen edges beside the header and the body.
        for area in [(0, 0, 10, 28), (310, 0, 10, 28), (0, 28, 6, 174), (319, 28, 1, 174)] {
            assert_plain(&canvas, area, BG);
        }
        // Home and Log rows reach the tabs.
        if !matches!(bottom_screen.body, Bottom::Home(_) | Bottom::Log(_)) {
            assert_plain(&canvas, (0, 198, 320, 4), BG);
        }
        assert_same(&canvas, &quiet, (0, 202, 320, 38));
        if !matches!(bottom_screen.body, Bottom::Menu(_)) {
            assert_plain(&canvas, (312, 150, 8, 52), BG);
        }
        for (x, tab) in TAB_MIDDLES.into_iter().zip(Tab::ALL) {
            assert_eq!(touch(&bottom_screen, x, 221), Some(Touch::Tab(tab)));
        }
    }
}

/// The top of a plain card holding the most rows.
const WIDE_TOP: i32 = 14;

#[test]
fn a_long_prompt_stays_on_its_sheet() {
    let mut bottom_screen = sample("titles-panel-new");
    let prompt = std::sync::Arc::make_mut(bottom_screen.prompt.as_mut().unwrap());
    prompt.alternative = None;
    prompt.lines = vec![Line::new("Frees 2.7 GB", Tone::Muted), Line::new("Deletes save data", Tone::Bad)];
    let mut wide = bottom_screen.clone();
    let prompt = std::sync::Arc::make_mut(wide.prompt.as_mut().unwrap());
    (prompt.title, prompt.name) = (long(), long());
    prompt.lines = vec![Line::new(long(), Tone::Bad), Line::new(long(), Tone::Muted), Line::new(long(), Tone::Plain)];
    (prompt.cancel.label, prompt.confirm) = (long(), Some(Command::new(Key::A, long())));
    let (narrow_canvas, wide_canvas) = (bottom(&bottom_screen), bottom(&wide));
    // The wide card holds four rows, which lift its top.
    for area in [
        (0, 0, 320, WIDE_TOP),
        (0, 194, 320, 46),
        (0, WIDE_TOP, 16, 194 - WIDE_TOP),
        (304, WIDE_TOP, 16, 194 - WIDE_TOP),
    ] {
        assert_same(&narrow_canvas, &wide_canvas, area);
    }
    // The sheet's own padding stays clear.
    let (top, high) = (WIDE_TOP + 4, 190 - WIDE_TOP - 4);
    for area in [(20, top, 280, 8), (20, 181, 280, 9), (18, top, 12, high), (290, top, 12, high)] {
        assert_plain(&wide_canvas, area, SHEET);
    }
    assert_same(&narrow_canvas, &wide_canvas, (156, 146, 8, 34));
    assert_eq!(touch(&wide, 93, 163), Some(Touch::Key(Key::B)));
}
