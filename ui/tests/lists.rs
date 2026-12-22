//! Titles and Activity: the lists above, the controls below.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::canvas::record::{self, Clip};
use ui::font::FINE;
use ui::model::*;
use ui::screens::*;
use ui::{Canvas, Language};

const KEY: fn(Key) -> Option<Touch> = |key| Some(Touch::Key(key));
/// The widest label a control holds.
const CONTROL_LABEL_WIDTH: i32 = 56;
/// A control's width, and a label's room at each side.
const CONTROL_WIDTH: i32 = 58;
const LABEL_MARGIN: i32 = 4;
/// Labels still nearer the edge; the list only shrinks.
const TIGHT_LABELS: [&str; 1] = ["When done"];
/// Where the control row and the chips rows sit.
const CONTROLS_Y: i32 = 186;
const CHIPS_Y: i32 = 152;
const TITLE_CHIPS_Y: i32 = 145;

fn label_of(action: &Action) -> String {
    Language::DEFAULT.text(action.binding.label).to_string()
}

/// Each action's label.
fn labels_of(bottom_screen: &BottomScreen) -> Vec<String> {
    match &bottom_screen.body {
        Bottom::TitlePanel(title_panel) => title_panel.actions.iter().map(label_of).collect(),
        Bottom::JobPanel(job_panel) => job_panel.actions.iter().map(label_of).collect(),
        _ => Vec::new(),
    }
}

#[test]
fn every_label_fits_its_control() {
    let fixed = [
        "Up", "Down", "QR code", "LCD off", "Exit", "Stop", "Start", "Line ↑", "Line ↓", "Older", "Newer", "Save",
        "Page ↑", "Page ↓",
    ];
    let sampled = samples::bottoms().into_iter().flat_map(|(_, bottom_screen)| labels_of(&bottom_screen));
    let roomy = CONTROL_WIDTH - 2 * LABEL_MARGIN;
    for label in fixed.iter().map(ToString::to_string).chain(sampled) {
        let most = if TIGHT_LABELS.contains(&label.as_str()) { CONTROL_LABEL_WIDTH } else { roomy };
        assert!(FINE.width(&label) <= most, "{label}: {} of {most}", FINE.width(&label));
    }
    assert!(TIGHT_LABELS.iter().all(|label| FINE.width(label) > roomy), "a listed label has room now");
}

#[test]
fn long_names_stay_inside_their_rects() {
    for name in ["jobs-panel-long", "jobs-panel-extract", "titles-panel-long"] {
        let canvas = bottom(&sample(name));
        // Beside the cards.
        assert_plain(&canvas, (0, 32, 8, 110), BG);
        assert_plain(&canvas, (312, 32, 8, 110), BG);
    }
    let lists =
        ["titles-list-long", "titles-list-tags", "titles-list-widest", "titles-list-grouped", "jobs-list-extract"];
    for name in lists.into_iter().chain(["jobs-list-done"]) {
        let canvas = top(&sample_top(name));
        for y in 55..215 {
            for x in 389..394 {
                assert!([packed(BG), packed(SELECTED)].contains(&canvas.pixel(x, y)), "{name}: ink at {x},{y}");
            }
        }
    }
}

/// The filter chips that fit between the arrow keys.
fn chips_from(shown: std::ops::Range<usize>) -> Vec<Touch> {
    let filters = shown.map(Touch::Filter);
    [Touch::Key(Key::Left)].into_iter().chain(filters).chain([Touch::Key(Key::Right)]).collect()
}

/// From All, six filters answer, the cut ones too.
fn title_chips() -> Vec<Touch> {
    chips_from(0..6)
}

#[test]
fn the_title_panel_answers_where_it_draws() {
    let bottom_screen = sample("titles-panel");
    assert_eq!(sweep(&bottom_screen, CONTROLS_Y), [Key::Up, Key::Down, Key::A, Key::X, Key::Y].map(Touch::Key));
    assert_eq!(sweep(&bottom_screen, TITLE_CHIPS_Y), title_chips());
    // Gaps around the chips answer them; the card does not.
    assert_eq!(sweep(&bottom_screen, 139), title_chips());
    assert_eq!(sweep(&bottom_screen, 163), title_chips());
    assert_eq!(sweep(&bottom_screen, 137), []);
    assert_eq!(touch(&bottom_screen, 40, 90), None);
    assert_eq!(touch(&bottom_screen, 40, 5), None);
}

#[test]
fn a_tap_on_a_cut_chip_selects_it() {
    // From All, System shows cut before the arrow.
    let first = sample("titles-panel");
    assert_eq!(touch(&first, 290, TITLE_CHIPS_Y), Some(Touch::Filter(5)));
    assert_eq!(touch(&first, 293, TITLE_CHIPS_Y), Some(Touch::Key(Key::Right)));
    // From Homebrew, a sliver of DS shows after the arrow.
    let last = sample("titles-panel-firm");
    assert_eq!(touch(&last, 30, TITLE_CHIPS_Y), Some(Touch::Filter(2)));
    assert_eq!(touch(&last, 26, TITLE_CHIPS_Y), Some(Touch::Key(Key::Left)));
    for (name, shown) in [("titles-panel-firm", 2..7), ("titles-panel-gba", 0..6), ("titles-panel-ds", 0..6)] {
        assert_eq!(sweep(&sample(name), TITLE_CHIPS_Y), chips_from(shown), "{name}");
    }
}

#[test]
fn a_disabled_action_answers_nothing() {
    let bottom_screen = sample("titles-panel-empty");
    assert_eq!(sweep(&bottom_screen, CONTROLS_Y), [Key::Up, Key::Down, Key::Y].map(Touch::Key));
    assert_eq!(sweep(&bottom_screen, TITLE_CHIPS_Y), title_chips());
    let bottom_screen = sample("jobs-panel-off");
    assert_eq!(sweep(&bottom_screen, CONTROLS_Y), [Key::Up, Key::Down, Key::Select].map(Touch::Key));
}

#[test]
fn the_job_panel_answers_where_it_draws() {
    let bottom_screen = sample("jobs-panel");
    assert_eq!(sweep(&bottom_screen, CONTROLS_Y), [Key::Up, Key::Down, Key::X, Key::Select].map(Touch::Key));
    // One list: no chips or arrows above the controls.
    assert_eq!(sweep(&bottom_screen, CHIPS_Y), []);
    let bottom_screen = sample("jobs-panel-done");
    assert_eq!(sweep(&bottom_screen, CONTROLS_Y), [Key::Up, Key::Down, Key::X, Key::Select].map(Touch::Key));
}

#[test]
fn empty_panels_keep_their_arrows() {
    let bottom_screen = sample("jobs-panel-empty");
    assert_eq!(sweep(&bottom_screen, CONTROLS_Y), [Key::Up, Key::Down].map(Touch::Key));
}

#[test]
fn tick_rows_and_two_buttons_answer() {
    let bottom_screen = sample("titles-panel-uninstall");
    assert_eq!(sweep(&bottom_screen, 170), [Key::B, Key::Y].map(Touch::Key));
    for (i, y) in [(0, 97), (1, 118), (2, 140)] {
        assert_eq!(touch(&bottom_screen, 100, y), Some(Touch::Row(i)), "row {i}");
    }
    // The gap between two rows, and the card's padding.
    assert_eq!(touch(&bottom_screen, 100, 107), None);
    assert_eq!(touch(&bottom_screen, 20, 118), None);
    assert_eq!(touch(&bottom_screen, 100, 20), None);
    assert_eq!(touch(&bottom_screen, 40, 170), KEY(Key::B));
    assert_eq!(touch(&bottom_screen, 260, 170), KEY(Key::Y));
}

#[test]
fn a_disabled_tick_row_answers_nothing() {
    let bottom_screen = sample("titles-panel-uninstall-off");
    assert_eq!(touch(&bottom_screen, 100, 97), None);
    assert_eq!(touch(&bottom_screen, 100, 118), Some(Touch::Row(1)));
}

#[test]
fn the_install_and_new_prompts_answer_their_buttons() {
    let bottom_screen = sample("titles-panel-install");
    let y = (30..200).find(|y| sweep(&bottom_screen, *y).len() == 2).expect("two buttons") + 10;
    assert_eq!(sweep(&bottom_screen, y), [Key::B, Key::Y].map(Touch::Key));
    assert!((30..y).any(|row| sweep(&bottom_screen, row) == [Touch::Row(0)]));
    let bottom_screen = sample("titles-panel-new");
    let top = (30..200).find(|y| sweep(&bottom_screen, *y).len() == 3).expect("three buttons");
    let y = top + 10;
    assert_eq!(sweep(&bottom_screen, y), [Key::B, Key::X, Key::Y].map(Touch::Key));
    assert!((30..top).all(|row| sweep(&bottom_screen, row).is_empty()));
}

/// Where each screen writes Home's server state.
const HOME_DETAIL: Area = (20, 69, 280, 13);
const TOP_STATE: Area = (33, 29, 200, 13);

#[test]
fn waiting_for_wifi_reads_in_the_warning_colour_on_both_screens_in_every_theme() {
    for palette in palettes() {
        let warned = |name: &str| {
            let (mut upper, mut lower) = (Canvas::new(TOP.0, TOP.1), Canvas::new(BOTTOM.0, BOTTOM.1));
            upper.set_palette(palette);
            lower.set_palette(palette);
            draw_top(&mut upper, &sample_top(name));
            draw_bottom(&mut lower, &sample(name));
            let has = |canvas: &Canvas, area: Area| pixels(canvas, area).contains(&packed(palette.warning));
            (has(&upper, TOP_STATE), has(&lower, HOME_DETAIL))
        };
        assert_eq!(warned("home-offline"), (true, true), "{:06X}", palette.surface);
        assert_eq!(warned("home-off"), (false, false), "{:06X}", palette.surface);
    }
}

#[test]
fn home_and_log_buttons_sit_on_the_tabs() {
    assert_eq!(sweep(&sample("home"), CONTROLS_Y), [Key::X, Key::Select, Key::Start].map(Touch::Key));
    assert_eq!(touch(&sample("home"), 270, 58), KEY(Key::A));
    assert_eq!(touch(&sample("home-off"), 270, 58), KEY(Key::A));
    assert_eq!(touch(&sample("home-off"), 200, 58), KEY(Key::Y), "Remote install while the server is off");
    assert_eq!(touch(&sample("home-offline"), 200, 58), None, "dimmed without Wi-Fi");
    let keys = [Key::Up, Key::Down, Key::Left, Key::Right, Key::X].map(Touch::Key);
    assert_eq!(sweep(&sample("log"), CONTROLS_Y), keys);
    // The row ends where the tabs begin.
    assert_eq!(touch(&sample("log"), 20, 197), KEY(Key::Up));
    assert_eq!(touch(&sample("log"), 20, 198), None);
    assert_eq!(touch(&sample("log"), 20, 202), Some(Touch::Tab(Tab::Home)));
}

#[test]
fn rows_past_the_window_are_not_drawn() {
    let mut top_screen = sample_top("titles-list");
    let mut more = top_screen.clone();
    if let (Top::Titles(few), Top::Titles(many)) = (&mut top_screen.body, &mut more.body) {
        let extra = many.rows.rows[0].clone();
        many.rows.rows.extend([extra.clone(), extra]);
        few.rows.rows.truncate(TITLE_LIST_ROWS);
    }
    assert_same(&top(&top_screen), &top(&more), (0, 55, 390, 180));
    let mut top_screen = sample_top("jobs-list-many");
    if let Top::Jobs(job_list) = &mut top_screen.body {
        job_list.rows.rows.truncate(JOB_LIST_ROWS);
    }
    assert_same(&top(&top_screen), &top(&sample_top("jobs-list-many")), (0, 55, 390, 180));
}

#[test]
fn empty_lists_say_so() {
    for name in ["titles-list-empty", "jobs-list-empty"] {
        let canvas = top(&sample_top(name));
        assert!(pixels(&canvas, (150, 120, 100, 40)).iter().any(|pixel| *pixel != packed(BG)), "{name}");
    }
}

/// Every pixel of `area` is `color`.
fn all_of(canvas: &Canvas, area: Area, color: u32) -> bool {
    pixels(canvas, area).iter().all(|pixel| *pixel == packed(color))
}

/// Cards with base, update and DLC in each state.
const PART_CARDS: [&str; 9] = [
    "titles-panel",
    "titles-panel-missing",
    "titles-panel-partial",
    "titles-panel-older",
    "titles-panel-older-wide",
    "titles-panel-update-missing",
    "titles-panel-dlc-newer",
    "titles-panel-game",
    "titles-panel-update-alone",
];

#[test]
fn part_values_and_marks_stay_inside_the_card() {
    for name in PART_CARDS {
        assert_inside_the_card(&bottom(&sample(name)));
    }
}

#[test]
fn a_part_in_part_shows_amber_and_a_whole_one_none() {
    let amber = |name: &str| pixels(&bottom(&sample(name)), TITLE_CARD).contains(&packed(ui::palette::DARK.warning));
    for name in ["titles-panel-partial", "titles-panel-older", "titles-panel-dlc-newer", "titles-panel-update-alone"] {
        assert!(amber(name), "{name}");
    }
    for name in ["titles-panel", "titles-panel-game"] {
        assert!(!amber(name), "{name}");
    }
}

/// A card of each type with a game's publisher.
const PUBLISHED: [&str; 4] =
    ["titles-panel", "titles-panel-dsiware-game", "titles-panel-gba-title", "titles-panel-game-boy"];

/// Sample `name` with `publisher` in its cell.
fn published(name: &str, publisher: &str) -> BottomScreen {
    let mut bottom_screen = sample(name);
    if let Bottom::TitlePanel(title_panel) = &mut bottom_screen.body {
        let mut cells = title_panel.item.as_mut().unwrap().cells.iter_mut();
        let cell = cells.find(|cell| cell.attribute == Attribute::Publisher).unwrap();
        cell.value = CellValue::Text(publisher.into(), Tone::Plain);
    }
    bottom_screen
}

#[test]
fn long_pills_and_a_long_publisher_stay_in_their_places() {
    for name in PUBLISHED {
        let mut bottom_screen = published(name, &long());
        if let Bottom::TitlePanel(title_panel) = &mut bottom_screen.body {
            title_panel.item.as_mut().unwrap().tags = vec![long(), long()];
        }
        let canvas = bottom(&bottom_screen);
        assert_inside_the_card(&canvas);
        // The strip ends where the header does.
        assert_plain(&canvas, (311, 30, 9, 22), BG);
    }
}

#[test]
fn a_long_publisher_ends_in_an_ellipsis_and_moves_nothing() {
    for name in PUBLISHED {
        record::start();
        let canvas = bottom(&published(name, &long()));
        let cut: Vec<Clip> = record::finish().into_iter().filter(|clip| clip.whole == long()).collect();
        assert_eq!(cut.len(), 1, "{name}: {cut:?}");
        assert!(cut[0].shown.ends_with('…') && cut[0].shown.len() > 12, "{name}: {cut:?}");
        let short = bottom(&published(name, "Owl"));
        let Clip { left, top, right, bottom: end, .. } = cut[0];
        let (x, y, w, h) = TITLE_CARD;
        // Around the cell, on all four sides.
        assert_same(&canvas, &short, (0, 0, 320, top));
        assert_same(&canvas, &short, (x, top, left - x, end - top));
        assert_same(&canvas, &short, (right, top, x + w - right, end - top));
        assert_same(&canvas, &short, (0, end, 320, y + h - end));
    }
}

fn with_devices(name: &str, edit: impl Fn(&mut Vec<Device>)) -> BottomScreen {
    let mut bottom_screen = sample(name);
    if let Bottom::Home(h) = &mut bottom_screen.body {
        edit(&mut h.devices);
    }
    bottom_screen
}

#[test]
fn home_draws_three_devices_and_counts_the_rest() {
    let five = bottom(&sample("home-five"));
    let swapped = with_devices("home-five", |devices| {
        devices[3].name = "Another".into();
        devices[4].address = "192.168.1.1".into();
    });
    assert_same(&five, &bottom(&swapped), (8, 96, 304, 51));
    assert!(!all_of(&five, (20, 147, 280, 12), PANEL), "the count line");
    for name in ["home-three", "home-one", "home-names"] {
        assert!(all_of(&bottom(&sample(name)), (20, 147, 280, 12), PANEL), "{name}: no count line");
    }
}

/// Runs of ink in a band, joined across small gaps.
fn runs(canvas: &Canvas, (top, height): (i32, i32), gap: i32) -> Vec<(i32, i32)> {
    let inked = |x: i32| !all_of(canvas, (x, top, 1, height), PANEL);
    let mut found: Vec<(i32, i32)> = Vec::new();
    for x in (8..312).filter(|x| inked(*x)) {
        match found.last_mut() {
            Some(last) if x - last.1 <= gap => last.1 = x,
            _ => found.push((x, x)),
        }
    }
    found
}

#[test]
fn the_widest_device_row_keeps_every_column_whole_and_apart() {
    let canvas = bottom(&sample("home-widest"));
    for y in [103, 133] {
        // Dot, name, address and amounts.
        let columns = runs(&canvas, (y + 2, 12), 5);
        assert_eq!(columns.len(), 4, "row at {y}: {columns:?}");
        assert!(columns.last().unwrap().1 <= 300, "row at {y} stays inside the card");
    }
    // Devices with its count, then the amounts' name.
    assert_eq!(runs(&canvas, (86, 11), 7).len(), 2);
}

#[test]
fn the_four_job_facts_stay_apart_at_their_widest() {
    let canvas = bottom(&sample("jobs-panel-widest"));
    let facts = runs(&canvas, (69, 28), 10);
    assert_eq!(facts.len(), 4, "{facts:?}");
    assert!(facts.last().unwrap().1 <= 302);
}

#[test]
fn a_full_name_wraps_inside_the_header_and_clears_the_card() {
    for name in ["titles-panel", "titles-panel-full-name", "titles-panel-full-name-widest", "titles-panel-long"] {
        let canvas = bottom(&sample(name));
        assert_plain(&canvas, (0, 29, 320, 2), BG);
        assert_plain(&canvas, (310, 0, 10, 28), BG);
    }
}
