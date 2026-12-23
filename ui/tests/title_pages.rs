//! Titles: filters, the View page, properties and prompts.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::model::*;

const KEY: fn(Key) -> Option<Touch> = |key| Some(Touch::Key(key));

#[test]
fn the_view_page_answers_each_choice_and_back() {
    for name in ["titles-view", "titles-view-date", "titles-view-columns"] {
        let bottom_screen = sample(name);
        let mut rows: Vec<Touch> = (32..198).filter_map(|y| touch(&bottom_screen, 100, y)).collect();
        rows.dedup();
        assert_eq!(rows, (0..8).map(Touch::Row).collect::<Vec<_>>(), "{name}");
        assert_eq!(touch(&bottom_screen, 10, 10), KEY(Key::B), "{name}");
    }
    // Eight rows of 19 pixels; switches flip from their track.
    let bottom_screen = sample("titles-view-columns");
    for i in 4..8 {
        assert_eq!(touch(&bottom_screen, 290, 32 + i * 21 + 8), Some(Touch::Row(i as usize)), "{i}");
    }
}

#[test]
fn hidden_title_columns_leave_their_room_empty() {
    // Island Villa's row, under the Games heading.
    let row = |x: i32, w: i32| (x, 72, w, 16);
    let bare = top(&sample_top("titles-list-bare"));
    assert_plain(&bare, row(300, 88), BG);
    let shown = top(&sample_top("titles-list-grouped"));
    assert!(pixels(&shown, row(300, 88)).iter().any(|pixel| *pixel != packed(BG)));
    // Without regions, EUR leaves the sizes alone.
    let sizes = top(&sample_top("titles-list-sizes"));
    assert_plain(&sizes, row(290, 40), BG);
    assert_same(&sizes, &shown, row(340, 48));
}

#[test]
fn properties_answer_back_and_their_four_buttons() {
    let firms = ["titles-properties-firm", "titles-properties-luma"];
    let pages = ["titles-properties", "titles-properties-file", "titles-properties-long", "titles-properties-dsiware"];
    for name in pages.into_iter().chain(firms) {
        let bottom_screen = sample(name);
        assert_eq!(touch(&bottom_screen, 10, 10), KEY(Key::B), "{name}");
        assert_eq!(sweep(&bottom_screen, 182), [Key::Up, Key::Down, Key::Left, Key::Right].map(Touch::Key), "{name}");
        assert!(sweep(&bottom_screen, 60).is_empty() && sweep(&bottom_screen, 145).is_empty(), "{name}");
    }
}

#[test]
fn property_rows_stay_on_the_page() {
    let firms = ["titles-properties-firm", "titles-properties-luma"];
    let names = [
        "titles-properties",
        "titles-properties-package",
        "titles-properties-end",
        "titles-properties-console-end",
        "titles-properties-reading",
        "titles-properties-reading-package",
        "titles-properties-names",
        "titles-properties-app-end",
        "titles-properties-file",
        "titles-properties-file-end",
        "titles-properties-app",
        "titles-properties-dsiware",
        "titles-properties-dsiware-end",
        "titles-properties-system",
        "titles-properties-card",
        "titles-properties-console",
        "titles-properties-demo",
        "titles-properties-update",
        "titles-properties-dlc",
    ];
    for name in names.into_iter().chain(firms) {
        let canvas = top(&sample_top(name));
        assert_plain(&canvas, (379, 30, 5, 184), PANEL);
        assert_plain(&canvas, (0, 24, 8, 192), BG);
    }
}

/// The prompt's buttons, left to right, at their row.
fn buttons(bottom_screen: &BottomScreen) -> Vec<Touch> {
    (100..200).map(|y| sweep(bottom_screen, y)).find(|found| found.len() >= 2).expect("buttons")
}

#[test]
fn launch_and_one_part_uninstall_ask_plainly() {
    for name in ["titles-panel-launch", "titles-panel-launch-idle", "titles-panel-uninstall-one"] {
        let bottom_screen = sample(name);
        assert_eq!(buttons(&bottom_screen), [Key::B, Key::Y].map(Touch::Key), "{name}");
        assert!(
            (0..200).all(|y| !sweep(&bottom_screen, y).iter().any(|touch| matches!(touch, Touch::Row(_)))),
            "{name}: no ticks"
        );
        let prompt = bottom_screen.prompt.as_ref().unwrap();
        assert!(prompt.icon.is_some() && prompt.alternative.is_none() && prompt.choices.is_empty(), "{name}");
    }
}

#[test]
fn a_prompt_leaves_its_answer_key_to_its_button() {
    for name in ["titles-list-launch", "titles-list-uninstall"] {
        let labels: Vec<(Vec<Key>, String)> =
            sample_top(name).hints.into_iter().map(|hint| (hint.keys.into_owned(), hint.label.into_owned())).collect();
        assert_eq!(labels, [(vec![Key::B], "Keep".to_string())], "{name}");
    }
}

#[test]
fn the_filter_lights_its_chip_and_pill() {
    let lit = bottom(&sample("titles-panel-games"));
    let all = bottom(&sample("titles-panel"));
    assert_ne!(pixels(&lit, (8, 135, 304, 20)), pixels(&all, (8, 135, 304, 20)));
    let games = top(&sample_top("titles-list-games"));
    let listed = top(&sample_top("titles-list"));
    assert_ne!(pixels(&games, (60, 26, 260, 22)), pixels(&listed, (60, 26, 260, 22)));
}

#[test]
fn fact_columns_fit_the_widest_label() {
    use ui::font::SMALL;
    use ui::screens::{fact_column, property_rows};
    // Labels from 20; StreetPass ID, the widest, ends at 90.
    assert_eq!(20 + SMALL.width("StreetPass ID"), 90);
    assert_eq!(fact_column(["Name", "StreetPass ID", "EULA"]), 90 + 12);
    assert_eq!(fact_column([]), 32);
    // A label past half the card stops at half.
    let wide = "Wide".repeat(30);
    assert_eq!(fact_column([wide.as_str()]), 20 + (378 - 20) / 2);
    // Ratings wrap less beside the narrower column.
    let ratings = "ESRB 13, USK 12, PEGI 12, PEGI PRT 12, BBFC 12, COB 12".to_string();
    let rows = property_rows(&[FactGroup {
        heading: "Title".into(),
        facts: vec![Pair::new("StreetPass ID", ratings)],
        ..FactGroup::default()
    }]);
    let values = rows.iter().filter_map(|row| match row {
        FactRow::Fact { value, .. } => Some(value.as_str()),
        FactRow::Heading(_) | FactRow::Line(_) | FactRow::Note(_) => None,
    });
    assert_eq!(values.collect::<Vec<_>>(), ["ESRB 13, USK 12, PEGI 12, PEGI PRT 12,", "BBFC 12, COB 12"]);
}

/// The fact page of a top sample.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn fact_page(name: &str) -> FactPage {
    match sample_top(name).body {
        Top::Properties(page) => page,
        _ => panic!("{name} is not a fact page"),
    }
}

#[test]
fn headings_leave_the_label_column_to_the_labels() {
    use ui::font::SMALL;
    // "Download Play" is the widest label; headings span the row.
    let page = fact_page("titles-properties-package");
    assert_eq!(page.value_left, 20 + SMALL.width("Download Play") + 12);
    let headings: Vec<&FactRow> = page.rows.rows.iter().filter(|row| row.label().is_none()).collect();
    assert_eq!(headings, [&FactRow::Heading("Package".into())]);
}

#[test]
fn each_group_starts_with_its_heading() {
    let first = fact_page("titles-properties");
    assert_eq!(first.rows.rows[0], FactRow::Heading("Title".into()));
    let app = fact_page("titles-properties-app-end");
    assert!(app.rows.rows.contains(&FactRow::Heading("Homebrew".into())));
    assert!(!app.rows.rows.contains(&FactRow::Heading("Store data".into())));
    let end = fact_page("titles-properties-end");
    assert!(end.rows.rows.contains(&FactRow::Heading("Store data".into())));
    assert!(end.rows.rows.last().is_some_and(|row| row.label().is_some()));
}

#[test]
fn a_heading_is_drawn_on_its_row_alone() {
    let canvas = top(&sample_top("titles-properties-package"));
    // Its name, then a rule through the value column.
    assert!(pixels(&canvas, (20, 30, 60, 16)).iter().any(|pixel| *pixel != packed(PANEL)));
    assert_plain(&canvas, (120, 30, 250, 8), PANEL);
    assert!(pixels(&canvas, (120, 38, 250, 1)).iter().all(|pixel| *pixel != packed(PANEL)));
    assert_plain(&canvas, (120, 39, 250, 7), PANEL);
}
