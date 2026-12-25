//! The Titles sections, homebrew rows and their cards.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::model::*;
use ui::palette::DARK;
use ui::screens::*;
use ui::{Canvas, Label, Language};

const CONTROLS_Y: i32 = 186;
/// Where the list starts, and how tall its lines are.
const ROWS_TOP: i32 = 51;
const ROW_HEIGHT: i32 = 20;
const SECTION_HEIGHT: i32 = 15;
/// Homebrew cards: apps, files and FIRMs.
const RELEASE_CARDS: [&str; 12] = [
    "titles-panel-homebrew",
    "titles-panel-dsiware",
    "titles-panel-unchecked",
    "titles-panel-file",
    "titles-panel-file-bare",
    "titles-panel-homebrew-widest",
    "titles-panel-file-widest",
    "titles-panel-firm",
    "titles-panel-firm-current",
    "titles-panel-firm-date",
    "titles-panel-luma",
    "titles-panel-luma-newer",
];

#[expect(clippy::panic, reason = "test helper fails the test")]
fn panel_of(name: &str) -> TitlePanel {
    match sample(name).body {
        Bottom::TitlePanel(title_panel) => title_panel,
        _ => panic!("{name} is no title panel"),
    }
}

#[test]
fn homebrew_cards_answer_their_buttons() {
    for name in RELEASE_CARDS.into_iter().chain(["titles-panel-system"]) {
        let bottom_screen = sample(name);
        assert_eq!(
            sweep(&bottom_screen, CONTROLS_Y),
            [Key::Up, Key::Down, Key::A, Key::X, Key::Y].map(Touch::Key),
            "{name}"
        );
    }
}

#[test]
fn every_row_says_options_on_both_screens() {
    let (label, second) = ("Options", "Details");
    let actions = panel_of("titles-panel-file").actions;
    assert_eq!(Language::DEFAULT.text(actions[0].binding.label), label);
    assert_eq!((actions[1].binding.key, Language::DEFAULT.text(actions[1].binding.label)), (Key::X, second));
    for name in ["titles-list-homebrew-file", "titles-list-homebrew", "titles-list-grouped", "titles-list-dsiware"] {
        let top = sample_top(name);
        assert_eq!(top.hints.len(), 2, "{name}");
        assert_eq!((&*top.hints[0].keys, &*top.hints[0].label), ([Key::A].as_slice(), label));
        assert_eq!((&*top.hints[1].keys, &*top.hints[1].label), ([Key::L, Key::R].as_slice(), "Search"));
    }
}

#[test]
fn a_files_menu_has_four_rows() {
    let bottom_screen = sample("titles-actions-file");
    for (i, y) in [(0, 45), (1, 73), (2, 101), (3, 129)] {
        assert_eq!(touch(&bottom_screen, 100, y), Some(Touch::Row(i)), "{i}");
    }
    assert_eq!(touch(&bottom_screen, 100, 157), None);
    assert_eq!(touch(&bottom_screen, 20, 12), Some(Touch::Key(Key::B)));
}

#[test]
fn the_menu_of_the_apps_own_file_dims_delete_alone() {
    let bottom_screen = sample("titles-actions-file-own");
    for (i, y) in [(0, 45), (1, 73), (2, 101)] {
        assert_eq!(touch(&bottom_screen, 100, y), Some(Touch::Row(i)), "{i}");
    }
    assert_eq!(touch(&bottom_screen, 100, 129), None);
    // Dimmed text is fainter than the row that acts.
    let canvas = bottom(&bottom_screen);
    let brightest = |y: i32| pixels(&canvas, (14, y - 6, 60, 12)).into_iter().max().unwrap_or_default();
    assert!(brightest(129) < brightest(101));
}

#[test]
fn a_firms_menu_dims_launch_above_its_file_and_luma_adds_game_patching() {
    let firm = sample("titles-actions-firm");
    let rows = |screen: &BottomScreen| [45, 73, 101].map(|y| touch(screen, 100, y));
    assert_eq!(rows(&firm), [None, Some(Touch::Row(1)), Some(Touch::Row(2))]);
    let luma = sample("titles-actions-luma");
    assert_eq!(rows(&luma), [None, Some(Touch::Row(1)), Some(Touch::Row(2))]);
    assert_eq!(touch(&luma, 270, 73), Some(Touch::Switch(1)));
    assert_eq!(touch(&sample("titles-actions-luma-restart"), 270, 73), Some(Touch::Switch(1)));
    assert_eq!(touch(&sample("titles-actions-luma-unknown"), 270, 73), Some(Touch::Row(1)));
    for bottom_screen in [firm, luma] {
        assert_eq!(touch(&bottom_screen, 20, 12), Some(Touch::Key(Key::B)));
    }
    for name in [
        "titles-panel-luma-patching-off",
        "titles-panel-luma-patching-on",
        "titles-panel-luma-patching-restart",
        "titles-panel-luma-patching-restart-busy",
    ] {
        let prompt = sample(name).prompt.expect("a prompt");
        assert_eq!(prompt.confirm.as_ref().map(|command| command.key), Some(Key::Y), "{name}");
    }
}

/// What drawing `screen` wrote, with where.
fn written(screen: &BottomScreen) -> Vec<ui::canvas::record::Drawn> {
    let mut canvas = Canvas::new(BOTTOM.0, BOTTOM.1);
    canvas.set_language(samples::texts::language());
    ui::canvas::record::start();
    draw_bottom(&mut canvas, screen);
    ui::canvas::record::finish_with_texts().1
}

#[test]
fn a_dimmed_launch_says_why_apart_from_its_name_and_never_cuts_the_name() {
    let texts = |label: Label| Language::DEFAULT.text(label).to_string();
    for (name, why) in [
        ("titles-actions-firm", Label::TitleLaunchNoApp),
        ("titles-actions-off", Label::TitleLaunchRunning),
        ("titles-actions-no-files", Label::StoreStandingNoFiles),
    ] {
        let drawn = written(&sample(name));
        let launch = drawn.iter().find(|one| one.text == texts(Label::TitleLaunch)).unwrap();
        let reason = drawn.iter().find(|one| one.text == texts(why)).unwrap();
        assert!(reason.x > launch.right, "{name}: the reason starts after the name");
        // No chevron: the reason ends where a value does.
        assert!(reason.right > BOTTOM.0 - 20, "{name}: the reason is right-aligned");
        assert!(reason.face.size_px < launch.face.size_px, "{name}: the reason is the smaller note");
    }
    // A long reason gives way; the name stays whole.
    let (name, why) =
        ("Launch this title in its own app", "not launchable because its file is of a kind no console can start");
    let Bottom::Menu(mut menu) = sample("titles-actions-firm").body else { panic!("not a menu") };
    (menu.rows.rows[0].name, menu.rows.rows[0].value) = (name.into(), why.into());
    let drawn = written(&BottomScreen { body: Bottom::Menu(menu), ..sample("titles-actions-firm") });
    let launch = drawn.iter().find(|one| one.text == name).expect("the name is drawn whole");
    let reason = drawn.iter().find(|one| one.text.starts_with("not launchable")).unwrap();
    assert!(reason.text.chars().count() < why.chars().count() && reason.x >= launch.right, "the reason gives way");
}

#[test]
fn homebrew_tables_stay_inside_the_card() {
    for name in RELEASE_CARDS.into_iter().chain(["titles-panel-system"]) {
        let canvas = bottom(&sample(name));
        assert_inside_the_card(&canvas);
        assert_plain(&canvas, (0, 32, 8, 128), BG);
    }
    for name in RELEASE_CARDS {
        assert_eq!(card_of(name).card, CardType::Homebrew, "{name}");
    }
    assert_eq!(card_of("titles-panel-system").card, CardType::System);
}

/// The label of the card's play or screen time.
fn time_label(name: &str) -> String {
    let time = card_of(name)
        .cells
        .into_iter()
        .find(|cell| [Attribute::PlayTime, Attribute::ScreenTime].contains(&cell.attribute));
    time.expect("a time").label
}

#[test]
fn games_count_play_time_and_the_rest_screen_time() {
    for name in
        ["titles-panel", "titles-panel-card", "titles-panel-widest", "titles-panel-forwarder", "titles-panel-gba-title"]
    {
        assert_eq!(time_label(name), "Play time", "{name}");
    }
    for name in ["titles-panel-homebrew", "titles-panel-dsiware", "titles-panel-system", "titles-panel-unchecked"] {
        assert_eq!(time_label(name), "Screen time", "{name}");
    }
    let never = [Attribute::ScreenTime, Attribute::Launches, Attribute::Last];
    let dash = CellValue::Text("—".into(), Tone::Muted);
    assert!(never.into_iter().all(|attribute| cell("titles-panel-unchecked", attribute).value == dash));
}

#[test]
fn dsiware_homebrew_shows_its_file_version_as_current_and_ds_mode() {
    let said = |attribute| cell("titles-panel-dsiware", attribute).value;
    assert_eq!(said(Attribute::Version), CellValue::Text("27.25.1".into(), Tone::Plain));
    assert_eq!(said(Attribute::Latest), CellValue::Text("—".into(), Tone::Muted));
    assert_eq!(said(Attribute::Via), CellValue::Text("DS mode".into(), Tone::Plain));
    let canvas = top(&sample_top("titles-list-dsiware"));
    // TWiLight Menu++ is the seventh line under the window's top.
    assert_eq!(ink_at(&canvas, ROWS_TOP + 6 * ROW_HEIGHT), DARK.text);
}

#[test]
fn sections_are_lower_than_rows() {
    // Games, two games and System lead to Plaza, selected.
    let canvas = top(&sample_top("titles-list-grouped"));
    let y = ROWS_TOP + 2 * SECTION_HEIGHT + 2 * ROW_HEIGHT;
    assert_plain(&canvas, (250, y, 20, ROW_HEIGHT), DARK.selected_band);
    assert_plain(&canvas, (250, y - 1, 20, 1), BG);
    assert_plain(&canvas, (250, y + ROW_HEIGHT, 20, 1), BG);
}

#[test]
fn rows_past_the_window_are_not_drawn_with_sections() {
    let mut few = sample_top("titles-list-grouped");
    let mut more = few.clone();
    if let (Top::Titles(short), Top::Titles(long)) = (&mut few.body, &mut more.body) {
        let extra = long.rows.rows[1].clone();
        long.rows.rows.extend([extra.clone(), extra]);
        short.rows.rows.truncate(TITLE_LIST_ROWS);
    }
    assert_same(&top(&few), &top(&more), (0, 51, 390, 180));
}

fn rgb(pixel: u16) -> [i32; 3] {
    [i32::from(pixel >> 11 & 31) * 8, i32::from(pixel >> 5 & 63) * 4, i32::from(pixel & 31) * 8]
}

fn distance(first: u16, second: u16) -> i32 {
    rgb(first).iter().zip(rgb(second)).map(|(x, y)| (x - y).pow(2)).sum()
}

/// The colour nearest the strongest ink of a line's detail.
fn detail_ink(canvas: &Canvas, line: i32) -> u32 {
    ink_at(canvas, ROWS_TOP + SECTION_HEIGHT + (line - 1) * ROW_HEIGHT)
}

/// The colour nearest the detail's strongest ink at row `y`.
fn ink_at(canvas: &Canvas, y: i32) -> u32 {
    let area = pixels(canvas, (285, y + 3, 46, 14));
    let strongest = area.into_iter().max_by_key(|pixel| distance(*pixel, packed(BG))).unwrap();
    [DARK.warning, DARK.muted_text, DARK.text]
        .into_iter()
        .min_by_key(|color| distance(strongest, packed(*color)))
        .unwrap()
}

#[test]
fn versions_and_days_take_the_colour_of_their_news() {
    let canvas = top(&sample_top("titles-list-homebrew"));
    // Checkpoint is outdated twice; KGB unknown; the rest current.
    let found: Vec<u32> = (1..8).map(|line| detail_ink(&canvas, line)).collect();
    let (warning, muted, ink) = (DARK.warning, DARK.muted_text, DARK.text);
    assert_eq!(found, [ink, warning, warning, ink, ink, muted, ink]);
    let never = top(&sample_top("titles-list-never"));
    assert!((1..8).all(|line| detail_ink(&never, line) == muted));
}

#[test]
fn firm_versions_and_days_take_the_colour_of_their_news() {
    // Checkpoint's file, FBI, ftpd, GodMode9, KGB, Luma3DS, NetPass, open_agb_firm.
    let (warning, muted, ink) = (DARK.warning, DARK.muted_text, DARK.text);
    let inks = |name| {
        let canvas = top(&sample_top(name));
        (0..8).map(|line| ink_at(&canvas, ROWS_TOP + line * ROW_HEIGHT)).collect::<Vec<u32>>()
    };
    assert_eq!(inks("titles-list-firms"), [warning, ink, ink, warning, muted, ink, ink, warning]);
    assert_eq!(inks("titles-list-firms-current"), [warning, ink, ink, ink, muted, ink, ink, ink]);
}
