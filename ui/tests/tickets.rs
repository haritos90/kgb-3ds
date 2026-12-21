//! A title's menu, its tickets, and the play time card.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::model::*;
use ui::palette::DARK;
use ui::screens::*;

const KEY: fn(Key) -> Option<Touch> = |key| Some(Touch::Key(key));
/// The middle of each menu row.
const MENU_ROW_Y: [i32; 4] = [45, 73, 101, 129];
const CONTROLS_Y: i32 = 186;
/// The list's rows, and each column's left and width.
const ROWS_TOP: i32 = 55;
const ROW_HEIGHT: i32 = 20;
const NAME_COLUMN: (i32, i32) = (0, 170);
const ID_COLUMN: (i32, i32) = (178, 130);
const CONSOLE_COLUMN: (i32, i32) = (316, 72);
/// Every ticket card.
const CARDS: [&str; 6] = [
    "titles-ticket",
    "titles-ticket-unrestricted",
    "titles-ticket-update",
    "titles-ticket-no-match",
    "titles-ticket-refused",
    "titles-ticket-widest",
];
/// The console fact: the left column's third row.
const CONSOLE_FACT: Area = (16, 77, 176, 20);

#[test]
fn the_menu_answers_its_rows_and_back() {
    let bottom_screen = sample("titles-actions");
    for (i, y) in MENU_ROW_Y.into_iter().enumerate() {
        assert_eq!(touch(&bottom_screen, 100, y), Some(Touch::Row(i)), "row {i}");
    }
    assert_eq!(touch(&bottom_screen, 100, 200), None);
    assert_eq!(touch(&bottom_screen, 20, 12), KEY(Key::B));
}

#[test]
fn the_card_menu_answers_six_rows() {
    let bottom_screen = sample("titles-actions-card");
    let rows: Vec<i32> = (0..6).map(|i| 45 + i * 28).collect();
    for (i, y) in rows.into_iter().enumerate() {
        assert_eq!(touch(&bottom_screen, 100, y), Some(Touch::Row(i)), "row {i}");
    }
    assert_eq!(touch(&bottom_screen, 20, 12), KEY(Key::B));
}

#[test]
fn a_dimmed_row_answers_nothing() {
    let bottom_screen = sample("titles-actions-off");
    for y in [MENU_ROW_Y[0], MENU_ROW_Y[2], MENU_ROW_Y[3]] {
        assert_eq!(touch(&bottom_screen, 100, y), None, "at {y}");
    }
    assert_eq!(touch(&bottom_screen, 100, MENU_ROW_Y[1]), Some(Touch::Row(1)));
    // Dimmed text is fainter than the row that acts.
    let canvas = bottom(&bottom_screen);
    let brightest = |y: i32| pixels(&canvas, (14, y - 6, 60, 12)).into_iter().max().unwrap_or_default();
    assert!(brightest(MENU_ROW_Y[0]) < brightest(MENU_ROW_Y[1]));
    assert!(brightest(MENU_ROW_Y[2]) < brightest(MENU_ROW_Y[1]));
}

#[test]
fn the_ticket_panel_answers_its_buttons() {
    for name in ["titles-ticket", "titles-ticket-empty"] {
        let bottom_screen = sample(name);
        assert_eq!(sweep(&bottom_screen, CONTROLS_Y), [Key::Up, Key::Down].map(Touch::Key), "{name}");
        assert_eq!(touch(&bottom_screen, 20, 12), KEY(Key::B), "{name}");
        assert_eq!(touch(&bottom_screen, 100, 90), None, "{name}");
    }
}

#[expect(clippy::panic, reason = "test helper fails the test")]
fn panel(name: &str) -> TicketPanel {
    match sample(name).body {
        Bottom::TicketPanel(ticket_panel) => ticket_panel,
        _ => panic!("{name} is a ticket card"),
    }
}

#[test]
fn ticket_facts_stay_whole_inside_the_card_and_their_columns() {
    for name in CARDS {
        assert!(ticket_facts_fit(&panel(name)), "{name}");
        let canvas = bottom(&sample(name));
        assert_plain(&canvas, (0, 32, 8, 128), BG);
        assert_plain(&canvas, (312, 32, 8, 128), BG);
        // Both paddings, between the columns, and under the rows.
        assert_plain(&canvas, (8, 40, 8, 112), PANEL);
        assert_plain(&canvas, (304, 40, 8, 112), PANEL);
        assert_plain(&canvas, (192, 37, 4, 100), PANEL);
        assert_plain(&canvas, (16, 138, 288, 14), PANEL);
    }
}

#[test]
fn the_console_word_takes_its_colour_on_the_card() {
    let has = |name: &str, color: u32| pixels(&bottom(&sample(name)), CONSOLE_FACT).contains(&packed(color));
    assert!(has("titles-ticket", DARK.success));
    assert!(has("titles-ticket-no-match", DARK.warning));
    for name in ["titles-ticket-unrestricted", "titles-ticket-update", "titles-ticket-refused"] {
        assert!(!has(name, DARK.success) && !has(name, DARK.warning), "{name}");
    }
}

#[test]
fn a_refused_export_keeps_the_summary_and_dashes_the_rest() {
    let ticket_panel = panel("titles-ticket-refused");
    let value = |facts: &[TicketFact], label: &str| {
        facts.iter().find(|ticket_fact| ticket_fact.label == label).unwrap().clone()
    };
    for (facts, label) in
        [(&ticket_panel.left, "Console"), (&ticket_panel.left, "Account"), (&ticket_panel.right, "Issuer")]
    {
        let fact = value(facts, label);
        assert_eq!((fact.value.as_str(), fact.verdict.as_str()), ("—", ""), "{label}");
    }
    assert_eq!(value(&ticket_panel.right, "Covers").value, "14 of 14");
    assert_eq!(
        value(&ticket_panel.left, "Ticket ID").value,
        value(&panel("titles-ticket-no-match").left, "Ticket ID").value
    );
}

/// A list row's column, inside its band.
fn cell(row: i32, (x, w): (i32, i32)) -> Area {
    (x, ROWS_TOP + row * ROW_HEIGHT + 2, w, ROW_HEIGHT - 4)
}

/// The list drawn without its selected band.
fn unselected(name: &str) -> (TopScreen, Canvas) {
    let mut top_screen = sample_top(name);
    if let Top::Tickets(ticket_list) = &mut top_screen.body {
        ticket_list.rows.cursor = None;
    }
    let canvas = top(&top_screen);
    (top_screen, canvas)
}

/// The colour nearest the strongest ink in a row's column.
fn ink(canvas: &Canvas, row: i32, column: (i32, i32)) -> u32 {
    let rgb = |pixel: u16| [i32::from(pixel >> 11 & 31) * 8, i32::from(pixel >> 5 & 63) * 4, i32::from(pixel & 31) * 8];
    let distance =
        |first: u16, second: u16| rgb(first).iter().zip(rgb(second)).map(|(x, y)| (x - y).pow(2)).sum::<i32>();
    let strongest =
        pixels(canvas, cell(row, column)).into_iter().max_by_key(|pixel| distance(*pixel, packed(BG))).unwrap();
    let colors = [DARK.success, DARK.warning, DARK.muted_text, DARK.text];
    colors.into_iter().min_by_key(|color| distance(strongest, packed(*color))).unwrap()
}

#[test]
fn each_row_ends_with_its_console_word_in_colour() {
    let (_, canvas) = unselected("titles-tickets");
    let words: Vec<u32> = (0..4).map(|row| ink(&canvas, row, CONSOLE_COLUMN)).collect();
    assert_eq!(words, [DARK.success, DARK.muted_text, DARK.muted_text, DARK.warning]);
    assert!((0..4).all(|row| ink(&canvas, row, ID_COLUMN) == DARK.muted_text));
    let (_, refused) = unselected("titles-tickets-refused");
    assert!((0..4).all(|row| ink(&refused, row, CONSOLE_COLUMN) == DARK.muted_text));
}

#[test]
fn two_tickets_of_one_part_are_told_apart() {
    let (top_screen, canvas) = unselected("titles-tickets");
    let Top::Tickets(ticket_list) = &top_screen.body else { panic!("a ticket list") };
    let [first, second] = [&ticket_list.rows.rows[0], &ticket_list.rows.rows[1]];
    assert_eq!((first.slot, &first.name), (second.slot, &second.name));
    assert_ne!(first.id, second.id);
    assert_eq!(pixels(&canvas, cell(0, NAME_COLUMN)), pixels(&canvas, cell(1, NAME_COLUMN)));
    assert_ne!(pixels(&canvas, cell(0, ID_COLUMN)), pixels(&canvas, cell(1, ID_COLUMN)));
}

#[test]
fn ticket_rows_keep_their_columns_apart() {
    for name in ["titles-tickets", "titles-tickets-many", "titles-tickets-widest"] {
        let (_, canvas) = unselected(name);
        let height = ROW_HEIGHT * TICKET_LIST_ROWS as i32;
        // Name to ID, and ID to the console word.
        assert_plain(&canvas, (NAME_COLUMN.1, ROWS_TOP, ID_COLUMN.0 - NAME_COLUMN.1, height), BG);
        assert_plain(
            &canvas,
            (ID_COLUMN.0 + ID_COLUMN.1, ROWS_TOP, CONSOLE_COLUMN.0 - ID_COLUMN.0 - ID_COLUMN.1, height),
            BG,
        );
    }
}

#[test]
fn a_long_title_stays_left_of_the_ticket_count() {
    let canvas = top(&sample_top("titles-tickets-many"));
    // "10 tickets" starts near x 341, on the strip.
    assert_plain(&canvas, (336, 24, 4, 20), BAR);
    let mut few = sample_top("titles-tickets-many");
    if let Top::Tickets(ticket_list) = &mut few.body {
        ticket_list.rows.rows.truncate(TICKET_LIST_ROWS);
    }
    let mut more = few.clone();
    if let Top::Tickets(ticket_list) = &mut more.body {
        let extra = ticket_list.rows.rows[0].clone();
        ticket_list.rows.rows.extend([extra.clone(), extra]);
    }
    assert_same(&top(&few), &top(&more), (0, 55, 390, 180));
}

#[test]
fn an_empty_ticket_list_says_so() {
    for name in ["titles-tickets-empty", "titles-tickets-loading"] {
        let canvas = top(&sample_top(name));
        assert!(pixels(&canvas, (150, 120, 100, 40)).iter().any(|pixel| *pixel != packed(BG)), "{name}");
    }
}

fn played_of(name: &str) -> CellValue {
    support::cell(name, Attribute::PlayTime).value
}

#[test]
fn the_widest_play_facts_stay_whole_inside_the_card() {
    let plain = |text: &str| CellValue::Text(text.into(), Tone::Plain);
    assert_eq!(played_of("titles-panel"), plain("86h 40m"));
    assert_eq!(played_of("titles-panel-short"), plain("40m"));
    assert_eq!(played_of("titles-panel-widest"), plain("9999h 59m"));
    assert_eq!(played_of("titles-panel-never"), CellValue::Text("—".into(), Tone::Muted));
    for name in ["titles-panel", "titles-panel-widest", "titles-panel-wide", "titles-panel-long"] {
        assert_inside_the_card(&bottom(&sample(name)));
    }
}

#[test]
fn the_heading_names_the_title_then_its_part_letter() {
    let header = (60, 0, 250, 28);
    let tinted = |name: &str, ink: u32| pixels(&bottom(&sample(name)), header).contains(&packed(ink));
    assert!(tinted("titles-ticket", DARK.success));
    // A long title is cut before the letter.
    assert!(tinted("titles-ticket-widest", DARK.warning));
    assert!(!tinted("titles-ticket-empty", DARK.success));
    assert_eq!(panel("titles-ticket").name, "Quarry Hunters 4 Ultimate");
}
