//! Settings: rows under headings, a value pill, Cancel, value lists.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::canvas::record;
use ui::font::{BODY, BOLD, LABEL, SMALL};
use ui::model::*;
use ui::palette::{DARK, Theme, ThemePalette};
use ui::screens::{MENU_ROWS, TOP, draw_top};

/// Pages whose every setting acts.
const PAGES: [&str; 6] = [
    "settings-web-theme",
    "settings-undo",
    "settings-switch",
    "settings-nand-on",
    "settings-edited",
    "settings-scrolled",
];
/// The Cancel button at the header's right.
const CANCEL: (i32, i32) = (290, 14);
/// A card's text: its left edge and width.
const CARD_TEXT: (i32, i32) = (22, 356);

#[expect(clippy::panic, reason = "test helper fails the test")]
fn menu_of(bottom_screen: &mut BottomScreen) -> &mut Menu {
    match &mut bottom_screen.body {
        Bottom::Menu(menu) => menu,
        _ => panic!("no menu"),
    }
}

/// Which of the six rows on `name` answer a tap.
fn answers(name: &str) -> Vec<bool> {
    let bottom_screen = sample(name);
    (0..MENU_ROWS).map(|i| touch(&bottom_screen, 160, row_y(i as i32)) == Some(Touch::Row(i))).collect()
}

#[test]
fn six_rows_answer_above_the_tabs_but_not_their_headings() {
    for name in PAGES.iter().filter(|name| **name != "settings-scrolled") {
        let mut bottom_screen = sample(name);
        // Exactly the settings answer: no heading, nothing greyed.
        let acting: Vec<bool> =
            menu_of(&mut bottom_screen).rows.rows.iter().map(|row| row.tone != Tone::Heading).collect();
        assert_eq!(answers(name), acting[..MENU_ROWS], "{name}");
        assert_eq!(touch(&bottom_screen, 160, 201), None, "{name}");
        assert_eq!(touch(&bottom_screen, 20, 14), Some(Touch::Key(Key::B)), "{name}");
    }
    assert_eq!(answers("settings-switch"), [false, true, false, true, true, true]);
    assert_eq!(answers("settings-access"), [false, true, true, true, true, true]);
    // Opening view: the Display heading and its five rows.
    assert_eq!(answers("settings-top"), [false, true, true, true, true, true]);
    // Half a row up: part rows and Lid closed answer.
    let scrolled = sample("settings-scrolled");
    assert_eq!(touch(&scrolled, 160, 33), Some(Touch::Row(0)));
    assert_eq!(touch(&scrolled, 160, 115), Some(Touch::Row(3)));
    assert_eq!(touch(&scrolled, 160, 199), Some(Touch::Row(6)));
    // The Console heading does not answer; rows under it do.
    assert_eq!(answers("settings"), [false, true, true, true, true, true]);
}

#[test]
fn nand_rows_answer_only_while_what_they_need_is_on() {
    // Debug options ends the page.
    assert_eq!(touch(&sample("settings-debug"), 160, row_y(5)), Some(Touch::Row(5)));
    // NAND access, fifth in the group's view, follows Debug options.
    assert_eq!(touch(&sample("settings-restart"), 160, row_y(4)), None);
    assert_eq!(touch(&sample("settings-nand"), 160, row_y(4)), Some(Touch::Row(4)));
}

#[test]
fn the_folder_row_answers_a_tap_and_shows_its_path() {
    let bottom_screen = sample("settings-folder");
    // The folder row is the fifth shown.
    assert_eq!(touch(&bottom_screen, 160, 32 + 28 * 4 + 13), Some(Touch::Row(4)));
    let Bottom::Menu(menu) = &bottom_screen.body else { panic!("no menu") };
    let row = menu.rows.rows.iter().find(|row| row.name == "Screenshots folder").unwrap();
    assert_eq!((row.value.as_str(), row.opens), ("/3ds/kgb/screenshots", Opens::Folder));
}

/// The drawn text of `path`'s end behind the cut mark.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn path_tail_drawn(drawn: &[record::Drawn], path: &str) -> record::Drawn {
    let is_tail =
        |text: &&record::Drawn| text.text.strip_prefix('…').is_some_and(|rest| rest.len() > 8 && path.ends_with(rest));
    drawn
        .iter()
        .find(is_tail)
        .cloned()
        .unwrap_or_else(|| panic!("no tail of {path} in {:?}", drawn.iter().map(|text| &text.text).collect::<Vec<_>>()))
}

#[test]
fn a_long_folder_shows_its_tail_on_the_row_and_on_the_card() {
    let Bottom::Menu(menu) = sample("settings-folder-long").body else { panic!("no menu") };
    let path = menu.rows.rows.iter().find(|row| row.opens == Opens::Folder).unwrap().value.clone();
    assert!(path.starts_with("/3ds/") && BODY.width(&path) > 200, "{path}");
    // Row: the name whole, then the tail, nothing else lost.
    record::start();
    let _ = bottom(&sample("settings-folder-long"));
    let (clips, drawn) = record::finish_with_texts();
    let tail = path_tail_drawn(&drawn, &path);
    let name = drawn.iter().find(|text| text.text == "Screenshots folder").expect("the name is whole");
    assert!(name.right < tail.x && tail.right <= 312, "name to {}, tail {}..{}", name.right, tail.x, tail.right);
    assert!(clips.iter().all(|clip| clip.whole == path), "{clips:?}");
    // The card: the large line, ending with the path's end.
    record::start();
    let _ = top(&sample_top("settings-folder-long"));
    let (clips, drawn) = record::finish_with_texts();
    let tail = path_tail_drawn(&drawn, &path);
    assert!(tail.right <= CARD_TEXT.0 + CARD_TEXT.1, "{}", tail.right);
    assert!(clips.iter().all(|clip| clip.whole == path), "{clips:?}");
    // A path that fits shows whole, on both.
    record::start();
    let _ = (top(&sample_top("settings-folder-chosen")), bottom(&sample("settings-folder-chosen")));
    let (clips, drawn) = record::finish_with_texts();
    assert_eq!(clips, []);
    assert_eq!(drawn.iter().filter(|text| text.text == "/DCIM/shots").count(), 2);
}

#[test]
fn the_selected_row_shows_its_value_as_a_pill() {
    let accent = |canvas: &ui::Canvas, row: i32| {
        let band = (150, 32 + 28 * row + 3, 150, 20);
        pixels(canvas, band).iter().filter(|pixel| **pixel == packed(DARK.chosen)).count()
    };
    // Date is selected; Screens off above shows plain text.
    let canvas = bottom(&sample("settings"));
    assert!(accent(&canvas, 5) > 1000 && accent(&canvas, 4) < 400, "{} {}", accent(&canvas, 5), accent(&canvas, 4));
    // A switch shows no pill.
    let mut pin = sample("settings-switch");
    menu_of(&mut pin).rows.cursor = Some(1);
    assert!(accent(&bottom(&pin), 1) < 400);
}

#[test]
fn cancel_shows_with_edits_and_answers_x() {
    assert_eq!(touch(&sample("settings-edited"), CANCEL.0, CANCEL.1), Some(Touch::Key(Key::X)));
    assert_eq!(touch(&sample("settings-switch"), CANCEL.0, CANCEL.1), None);
    let (edited, plain) = (bottom(&sample("settings-edited")), bottom(&sample("settings-switch")));
    assert_ne!(pixels(&edited, (200, 0, 120, 28)), pixels(&plain, (200, 0, 120, 28)));
    assert_plain(&plain, (200, 0, 120, 28), BG);
}

#[test]
fn a_draft_applies_or_throws_away_its_edits() {
    let saved = 4;
    let mut draft = Draft::default();
    assert!(!draft.has_changes() && draft.edited().is_none());
    draft.begin(saved);
    assert!(!draft.has_changes());
    *draft.edit(saved) = 7;
    assert_eq!((draft.has_changes(), *draft.shown(&saved)), (true, 7));
    // Cancel: nothing left to save; the saved value shows.
    draft.discard();
    assert_eq!((draft.take(), *draft.shown(&saved), draft.has_changes()), (None, 4, false));
    // Apply hands the edits over once.
    *draft.edit(saved) = 9;
    let edit = Edit { opened: saved, edited: 9 };
    assert_eq!((draft.take(), draft.take()), (Some(edit), None));
    // Opened and left alone, it has nothing to apply.
    draft.begin(saved);
    assert_eq!(draft.take(), None);
}

#[test]
fn the_picker_answers_its_rows_and_back() {
    let bottom_screen = sample("settings-date-list");
    let Bottom::Menu(menu) = &bottom_screen.body else { panic!("no menu") };
    let rows = menu.picker.as_ref().map_or(0, |picker| picker.options.len());
    assert_eq!(rows, 6);
    let mut found: Vec<Touch> = (0..240).filter_map(|y| touch(&bottom_screen, 100, y)).collect();
    found.dedup();
    assert_eq!(found, (0..rows).map(Touch::Row).collect::<Vec<_>>());
    assert_eq!(touch(&bottom_screen, 280, 26), Some(Touch::Key(Key::B)));
    assert_eq!(touch(&bottom_screen, 4, 120), None);
}

#[test]
fn a_long_value_list_scrolls_inside_its_card() {
    let ports = sample("settings-port-list");
    // Seven ports, six shown: a bar at the card's right.
    assert!(matches!(touch(&ports, 296, 100), Some(Touch::Scroll(_))));
    assert_eq!(touch(&ports, 100, 62), Some(Touch::Row(0)));
    let canvas = bottom(&ports);
    assert_ne!(pixels(&canvas, (290, 60, 12, 100)), pixels(&bottom(&sample("settings-date-list")), (290, 60, 12, 100)));
}

#[test]
fn long_picker_values_stay_on_the_card() {
    let mut bottom_screen = sample("settings-port-list");
    let (selected, default, samples) = (Some(5), Some(5), Vec::new());
    let picker = Picker { title: long(), options: vec![long(); 9], selected, default, cursor: 4, offset: 31, samples };
    menu_of(&mut bottom_screen).picker = Some(picker);
    let canvas = bottom(&bottom_screen);
    let dimmed = bottom(&sample("settings-port-list"));
    // Beside the card, the dimmed page stays as it was.
    for area in [(0, 0, 16, 202), (304, 0, 16, 202)] {
        assert_same(&canvas, &dimmed, area);
    }
}

#[test]
fn the_list_keeps_its_scroll_bar() {
    for name in PAGES {
        let canvas = bottom(&sample(name));
        assert!(pixels(&canvas, (306, 32, 12, 166)).iter().any(|pixel| *pixel != packed(BG)), "{name}");
    }
}

#[test]
fn every_name_fits_beside_its_value_or_pill() {
    // Rows end at 302; names start at 14.
    let (right, name_left, gap) = (302, 14, 8);
    let mut pages: Vec<BottomScreen> = PAGES.iter().map(|name| sample(name)).collect();
    // A path gives way to its name.
    let rows = pages.iter_mut().flat_map(|bottom_screen| menu_of(bottom_screen).rows.rows.clone());
    for row in rows.filter(|row| row.opens != Opens::Folder) {
        let beside_value = right - gap - BOLD.width(&row.value) - gap - name_left;
        let beside_pill = right - 3 - (LABEL.width(&row.value) + 36) - gap - name_left;
        let width = BODY.width(&row.name);
        assert!(width <= beside_value.min(beside_pill), "{}: {width} beside {}", row.name, row.value);
    }
    // The widest value and default note in a scrolling list.
    let room = 264 - 3 * 8 - 12;
    assert!(BODY.width("128 KiB") + 6 + SMALL.width("(default)") <= room);
    assert!(BODY.width("UTC\u{2212}12:00") + 6 + SMALL.width("(default)") <= room);
}

/// A row's middle on an unscrolled page.
fn row_y(row: i32) -> i32 {
    32 + 28 * row + 13
}

#[test]
fn a_switch_flips_at_a_tap_and_wins_over_the_bar() {
    // Access: PIN, under its heading.
    let bottom_screen = sample("settings-access");
    for x in [252, 268, 293, 301] {
        assert_eq!(touch(&bottom_screen, x, row_y(1)), Some(Touch::Switch(1)), "x {x}");
    }
    assert_eq!(touch(&bottom_screen, 251, row_y(1)), Some(Touch::Row(1)));
    assert_eq!(touch(&bottom_screen, 160, row_y(2)), Some(Touch::Row(2)));
    assert!(matches!(touch(&bottom_screen, 305, row_y(1)), Some(Touch::Scroll(_))));
    assert!(matches!(touch(&bottom_screen, 290, row_y(2)), Some(Touch::Scroll(_))));
    // A heading's width belongs to the bar's reach too.
    assert!(matches!(touch(&bottom_screen, 290, row_y(0)), Some(Touch::Scroll(_))));
    // A dimmed switch answers nothing: Bonjour does, NAND access not.
    let off = sample("settings-restart");
    assert_eq!(touch(&off, 270, row_y(3)), Some(Touch::Switch(3)));
    assert!(!matches!(touch(&off, 270, row_y(4)), Some(Touch::Switch(_))));
}

#[test]
fn switch_rows_name_their_default_and_draw_no_value() {
    let Bottom::Menu(menu) = sample("settings-switch").body else { panic!("no menu") };
    let switches: Vec<Switch> = menu
        .rows
        .rows
        .iter()
        .filter_map(|row| match row.opens {
            Opens::Switch(switch) => Some(switch),
            _ => None,
        })
        .collect();
    // Auto-start, Web page and Bonjour, between two headings.
    assert_eq!(switches.len(), 3);
    assert!(switches.iter().all(|switch| switch.is_on && switch.default == Some(true)));
    assert!(menu.rows.rows.iter().filter(|row| matches!(row.opens, Opens::Switch(_))).all(|row| row.value.is_empty()));
}

/// The row named `name` on sample `page`.
#[expect(clippy::panic, reason = "test helper fails the test")]
fn row_named(page: &str, name: &str) -> MenuRow {
    let Bottom::Menu(menu) = sample(page).body else { panic!("no menu on {page}") };
    menu.rows.rows.into_iter().find(|row| row.name == name).unwrap_or_else(|| panic!("no {name} on {page}"))
}

#[test]
fn a_greyed_row_names_the_setting_it_requires_unless_right_under_it() {
    let greyed = [
        ("settings-pin-off", "Sign out all browsers", "(requires PIN)"),
        ("settings-pin-off", "New app password", ""),
        ("settings-new-app-password-off", "New app password", ""),
        ("settings-restart", "NAND access", "(requires Debug options)"),
    ];
    for (page, name, note) in greyed {
        let row = row_named(page, name);
        // In the default's place; its value is not in effect.
        assert_eq!((row.is_enabled, row.note.as_str(), row.value.as_str()), (false, note, ""), "{page}");
    }
    // Enabled, the same rows show their value or their default.
    let enabled = [
        ("settings-access", "Sign out all browsers"),
        ("settings-access", "New app password"),
        ("settings-nand", "NAND access"),
    ];
    for (page, name) in enabled {
        let row = row_named(page, name);
        assert!(row.is_enabled && row.note.is_empty(), "{page} {name}");
    }
    assert_eq!(row_named("settings-access", "Sign out all browsers").value, "3");
    assert_eq!(row_named("settings-access", "New app password").value, "", "the letters show on the card alone");
    // The card says it where the default would be.
    let (greyed, enabled) = (top(&sample_top("settings-restart-nand")), top(&sample_top("settings-nand")));
    let line = (24, 80, 300, 14);
    assert_ne!(pixels(&greyed, line), pixels(&enabled, line), "no Requires line");
    let (under, made) =
        (top(&sample_top("settings-new-app-password-off")), top(&sample_top("settings-new-app-password")));
    assert_eq!(pixels(&under, line), pixels(&made, line), "a Requires line under App password");
}

#[test]
fn every_card_wraps_its_note_between_the_card_margins() {
    for (name, screen) in samples::tops() {
        let Top::Setting(help) = &screen.body else { continue };
        let Some(note) = help.note.clone() else { continue };
        for theme in Theme::ALL {
            let mut canvas = ui::Canvas::new(TOP.0, TOP.1);
            canvas.set_palette(theme.palette());
            record::start();
            draw_top(&mut canvas, &screen);
            let (clips, drawn) = record::finish_with_texts();
            let at = format!("{name} {theme:?}");
            // A long path may shorten; a note never does.
            assert!(clips.iter().all(|clip| !note.contains(&clip.whole)), "{at}: {clips:?}");
            // The note's lines in drawing order, below the value.
            let is_note = |text: &&record::Drawn| text.x == CARD_TEXT.0 && text.y > 140 && note.contains(&text.text);
            let lines: Vec<&str> = drawn.iter().filter(is_note).map(|text| text.text.as_str()).collect();
            assert_eq!(lines.join(" "), note, "{at}");
            assert!(lines.iter().all(|line| SMALL.width(line) <= CARD_TEXT.1), "{at}: {lines:?}");
            // Plain beside, and under the lines.
            let panel = theme.palette().panel;
            let right = CARD_TEXT.0 + CARD_TEXT.1;
            assert_plain(&canvas, (right + 2, 140, 10, 60), panel);
            assert_plain(&canvas, (12, 140, CARD_TEXT.0 - 12, 60), panel);
            assert_plain(&canvas, (CARD_TEXT.0, 210, CARD_TEXT.1, 4), panel);
        }
    }
}

#[test]
fn a_card_with_a_five_line_note_starts_it_higher_and_keeps_the_foot_clear() {
    let note = "Words that fill a card with a very long note again and again. ".repeat(5);
    let note = note.trim();
    assert_eq!(SMALL.wrap(note, CARD_TEXT.1).len(), 5);
    let mut screen = sample_top("settings-access");
    let Top::Setting(help) = &mut screen.body else { panic!("no card") };
    help.note = Some(note.to_string());
    let mut canvas = ui::Canvas::new(TOP.0, TOP.1);
    record::start();
    draw_top(&mut canvas, &screen);
    let (clips, drawn) = record::finish_with_texts();
    assert_eq!(clips, []);
    let lines: Vec<&record::Drawn> =
        drawn.iter().filter(|text| text.x == CARD_TEXT.0 && text.y > 140 && note.contains(&text.text)).collect();
    assert_eq!(lines.len(), 5);
    // The value ends at 135; the first line starts below.
    assert!(lines[0].y > 135 + 10 && lines[4].y < 210, "{} {}", lines[0].y, lines[4].y);
    assert_plain(&canvas, (CARD_TEXT.0, 210, CARD_TEXT.1, 4), DARK.panel);
}

#[test]
fn every_card_carries_its_note_but_five() {
    // Cards of settings the app describes with no note.
    let bare = ["Date format", "Time format", "System log level", "Screenshots folder"];
    let mut cards = 0;
    for (name, screen) in samples::tops() {
        let Top::Setting(help) = &screen.body else { continue };
        assert_eq!(help.note.is_none(), bare.contains(&help.name.as_str()), "{name}: {}", help.name);
        cards += 1;
    }
    assert!(cards > 50, "{cards} cards");
}

#[test]
fn a_greyed_card_keeps_its_note() {
    let greyed = ["settings-qr-life-pin-off", "settings-restart-nand", "settings-pin-off"];
    for name in greyed.into_iter().chain(["settings-new-app-password-off"]) {
        let Top::Setting(help) = sample_top(name).body else { panic!("no card on {name}") };
        // Under its setting, the New app password card names nothing.
        assert!((help.needs.is_some() || name == "settings-new-app-password-off") && help.note.is_some(), "{name}");
    }
}

#[test]
fn games_samples_match_open_hint_and_console_picker_options() {
    let section = sample_top("settings-games-section");
    assert_eq!(section.hints[0].label, "Open");

    let Bottom::Menu(old_menu) = sample("settings-games-picker").body else { panic!("no menu") };
    let old_picker = old_menu.picker.expect("Old 3DS picker");
    assert!(!old_picker.options.iter().any(|opt| opt == "Snes9x 2010" || opt == "Snes9x 2005+"));
    assert_eq!(old_picker.options.len(), 6);
    assert_eq!(old_picker.samples[2].as_deref(), Some("Slow on Old 3DS"));

    let Bottom::Menu(new_menu) = sample("settings-games-picker-new").body else { panic!("no menu") };
    let new_picker = new_menu.picker.expect("New 3DS picker");
    assert_eq!(new_picker.options.len(), 8);
    assert!(new_picker.options.iter().any(|opt| opt == "Snes9x 2010"));
    assert!(matches!(touch(&sample("settings-games-picker-new"), 296, 100), Some(Touch::Scroll(_))));
}
