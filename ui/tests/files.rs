//! The Files screens: the list above, the controls below.
#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::model::*;
use ui::screens::*;

const KEY: fn(Key) -> Option<Touch> = |key| Some(Touch::Key(key));

#[expect(clippy::panic, reason = "test helper fails the test")]
fn files_list(top_screen: &mut TopScreen) -> &mut FileList {
    match &mut top_screen.body {
        Top::Files(list) => list,
        _ => panic!("a Files sample"),
    }
}

fn gutter_is_clear(canvas: &ui::Canvas, from: i32, to: i32) {
    let clear = [packed(BG), packed(SELECTED)];
    for y in 51..211 {
        for x in from..to {
            assert!(clear.contains(&canvas.pixel(x, y)), "ink at {x},{y}");
        }
    }
}

#[test]
fn long_names_stay_left_of_the_scroll_thumb() {
    for name in ["browse-long", "browse-long-dates", "browse-dates", "browse-dates-only", "browse-names"] {
        gutter_is_clear(&top(&sample_top(name)), 389, 394);
    }
}

#[test]
fn dates_and_sizes_keep_their_columns() {
    // Between the date column's end and the size column's start.
    for name in ["browse-dates", "browse-dates-unknown", "browse-long-dates"] {
        let canvas = top(&sample_top(name));
        for y in 51..211 {
            for x in 320..327 {
                assert!([packed(BG), packed(SELECTED)].contains(&canvas.pixel(x, y)), "{name}: ink at {x},{y}");
            }
        }
    }
}

#[test]
fn rows_past_nine_are_not_drawn() {
    let mut nine = sample_top("browse");
    let mut twelve = sample_top("browse");
    let extra = files_list(&mut twelve).rows.rows[0].clone();
    files_list(&mut twelve).rows.rows.extend([extra.clone(), extra.clone(), extra]);
    files_list(&mut nine).rows.rows.truncate(FILE_LIST_ROWS);
    assert_same(&top(&nine), &top(&twelve), (0, 51, 390, 180));
}

#[test]
fn an_empty_folder_says_so() {
    let canvas = top(&sample_top("browse-empty"));
    assert!(pixels(&canvas, (150, 51, 100, 180)).iter().any(|pixel| *pixel != packed(BG)));
}

#[test]
fn the_panel_buttons_answer_where_they_are_drawn() {
    let bottom_screen = sample("browse-panel");
    // Keyboard arrows; View and Actions over Select and Open.
    assert_eq!(sweep(&bottom_screen, 147), [Key::Up, Key::Y, Key::X].map(Touch::Key));
    let low = [Key::Left, Key::Down, Key::Right, Key::Select, Key::A].map(Touch::Key);
    assert_eq!(sweep(&bottom_screen, 182), low);
    // The magnifier sits at the header's right.
    assert_eq!(sweep(&bottom_screen, 10), [Touch::Key(Key::B), Touch::Search]);
    for (x, y) in [(30, 147), (160, 147), (251, 147), (60, 164), (60, 129), (60, 200), (60, 90), (60, 110)] {
        assert_eq!(touch(&bottom_screen, x, y), None, "{x},{y}");
    }
    assert_eq!(touch(&bottom_screen, 70, 131), KEY(Key::Up));
    assert_eq!(touch(&bottom_screen, 192, 166), KEY(Key::Select));
    assert_eq!(touch(&bottom_screen, 310, 197), KEY(Key::A));
}

#[test]
fn a_panel_without_a_primary_or_a_parent_answers_less() {
    let bottom_screen = sample("browse-panel-long");
    assert_eq!(sweep(&bottom_screen, 182), [Key::Left, Key::Down, Key::Right, Key::Select].map(Touch::Key));
    let bottom_screen = sample("browse-panel-empty");
    assert_eq!(touch(&bottom_screen, 10, 10), None);
    assert_eq!(touch(&bottom_screen, 200, 147), KEY(Key::Y));
    assert_eq!(touch(&bottom_screen, 270, 147), KEY(Key::X));
    assert_eq!(touch(&bottom_screen, 200, 182), KEY(Key::Select));
    assert_eq!(touch(&bottom_screen, 270, 182), None);
}

#[test]
fn long_texts_stay_on_the_info_card() {
    let canvas = bottom(&sample("browse-panel-long"));
    assert_plain(&canvas, (303, 42, 8, 38), PANEL);
    assert_plain(&canvas, (0, 104, 6, 12), BG);
}

#[test]
fn a_preview_sits_in_its_room() {
    let canvas = bottom(&sample("browse-panel-picture"));
    assert!(pixels(&canvas, (18, 39, 58, 44)).iter().any(|pixel| *pixel != packed(PANEL)));
    assert_plain(&canvas, (11, 42, 7, 38), PANEL);
}

#[test]
fn grid_cells_answer_by_index() {
    let bottom_screen = sample("browse-grid");
    // Eight rows share the room: 19 pixels, gaps of 2.
    let cell = |i: i32| (8 + (i % 2) * 154 + 75, 32 + (i / 2) * 21 + 9);
    for i in [0, 2, 3, 4, 5, 6, 13, 14] {
        let (x, y) = cell(i);
        assert_eq!(touch(&bottom_screen, x, y), Some(Touch::Row(i as usize)), "{i}");
    }
    // Open, Extract and Rename, which two packages do not allow.
    for i in [1, 7, 8] {
        let (x, y) = cell(i);
        assert_eq!(touch(&bottom_screen, x, y), None, "disabled {i}");
    }
    // The gap between rows and between columns.
    assert_eq!(touch(&bottom_screen, 80, 52), None);
    assert_eq!(touch(&bottom_screen, 160, 41), None);
    assert_eq!(touch(&bottom_screen, 10, 10), KEY(Key::B));
    assert_eq!(touch(&bottom_screen, 250, 10), None);
}

#[test]
fn a_column_of_choices_answers_each_row() {
    // Seven rows of 22 pixels; a switch's cell flips anywhere.
    let seven = sample("browse-grid-view");
    for i in 0..7 {
        assert_eq!(touch(&seven, 100, 32 + i * 24 + 5), Some(Touch::Row(i as usize)), "{i}");
        assert_eq!(touch(&seven, 290, 32 + i * 24 + 11), Some(Touch::Row(i as usize)), "{i}");
    }
    assert_eq!(touch(&seven, 100, 200), None);
    let four = sample("browse-grid-four");
    assert_eq!(touch(&four, 100, 32 + 3 * 38 + 30), Some(Touch::Row(3)));
    assert_eq!(touch(&four, 100, 32 + 4 * 38 + 5), None);
}

#[test]
fn the_convert_page_answers_each_way() {
    let page = sample("convert-page");
    // Four rows share the room: 36 pixels, gaps of 2.
    for i in 0..4 {
        assert_eq!(touch(&page, 100, 32 + i * 38 + 18), Some(Touch::Row(i as usize)), "{i}");
    }
    assert_eq!(touch(&page, 100, 32 + 4 * 38 + 5), None);
    assert_eq!(touch(&page, 10, 10), KEY(Key::B));
    let options = sample("browse-grid-cartridge");
    assert_eq!(touch(&options, 8 + 154 + 75, 32 + 3 * 21 + 9), Some(Touch::Row(7)), "Convert");
    assert_eq!(touch(&options, 8 + 75, 32 + 3 * 21 + 9), None, "Install");
}

#[test]
fn cells_past_sixteen_are_ignored() {
    let mut bottom_screen = sample("browse-grid");
    if let Bottom::Grid(grid) = &mut bottom_screen.body {
        let extra = grid.cells[0].clone();
        grid.cells.extend(std::iter::repeat_n(extra, 4));
    }
    assert_eq!(touch(&bottom_screen, 80, 200), None);
    assert_eq!(touch(&bottom_screen, 80, 190), Some(Touch::Row(14)));
}

#[test]
fn long_cell_texts_stay_in_their_cells() {
    let canvas = bottom(&sample("browse-grid-long"));
    assert_plain(&canvas, (305, 58, 5, 8), PANEL);
}

#[test]
fn properties_answer_only_the_back_button() {
    for name in ["browse-properties", "browse-properties-many", "browse-properties-long"] {
        let bottom_screen = sample(name);
        assert_eq!(touch(&bottom_screen, 10, 10), KEY(Key::B), "{name}");
        assert!(sweep(&bottom_screen, 100).is_empty() && sweep(&bottom_screen, 190).is_empty(), "{name}");
    }
    let canvas = bottom(&sample("browse-properties-long"));
    assert_plain(&canvas, (301, 42, 10, 140), PANEL);
}

#[test]
fn the_viewer_buttons_answer_and_dim() {
    let bottom_screen = sample("browse-viewer");
    assert_eq!(sweep(&bottom_screen, 182), [Key::Left, Key::Right, Key::X, Key::B].map(Touch::Key));
    assert_eq!(touch(&bottom_screen, 10, 10), None);
    let first = sample("browse-viewer-first");
    assert_eq!(sweep(&first, 182), [Key::Right, Key::X, Key::B].map(Touch::Key));
    let last = sample("browse-viewer-long");
    assert_eq!(sweep(&last, 182), [Key::X, Key::B].map(Touch::Key));
    let canvas = bottom(&sample("browse-viewer-long"));
    assert_plain(&canvas, (301, 42, 10, 56), PANEL);
    // Y answers only where it can enlarge the picture.
    let small = sample("browse-viewer-small");
    assert_eq!(sweep(&small, 182), [Key::Left, Key::Right, Key::Y, Key::X, Key::B].map(Touch::Key));
    assert_eq!(sweep(&sample("browse-viewer-filled"), 182), sweep(&small, 182));
}

#[test]
fn a_picture_of_both_screens_answers_y_anywhere_and_fitted_names_it() {
    let both = sample("picture-screens");
    for (x, y) in [(0, 0), (160, 120), (10, 221), (319, 239)] {
        assert_eq!(touch(&both, x, y), KEY(Key::Y), "{x},{y}");
    }
    let fitted = sample("picture-screens-fitted");
    assert_eq!(sweep(&fitted, 182), [Key::Left, Key::Right, Key::Y, Key::X, Key::B].map(Touch::Key));
    let label = (131, 166, 58, 32);
    assert_ne!(pixels(&bottom(&fitted), label), pixels(&bottom(&sample("browse-viewer-small")), label));
}

#[test]
fn the_fill_button_shows_its_state() {
    let fill = (131, 166, 58, 32);
    let (plain, filled) = (bottom(&sample("browse-viewer-small")), bottom(&sample("browse-viewer-filled")));
    assert_ne!(pixels(&plain, fill), pixels(&filled, fill));
    for others in [(9, 166, 119, 32), (192, 166, 119, 32), (0, 0, 320, 160)] {
        assert_same(&plain, &filled, others);
    }
    // Dimmed while the picture already reaches an edge.
    let big = bottom(&sample("browse-viewer"));
    assert_ne!(pixels(&big, fill), pixels(&plain, fill));
    assert_same(&big, &plain, (192, 166, 119, 32));
}

/// The first row where a button answers.
fn buttons_top(bottom_screen: &BottomScreen) -> i32 {
    (30..200).find(|y| !sweep(bottom_screen, *y).is_empty()).expect("a button")
}

#[test]
fn a_prompt_with_facts_keeps_its_buttons() {
    let mut bottom_screen = sample("browse-ask-repack");
    std::sync::Arc::make_mut(bottom_screen.prompt.as_mut().unwrap()).confirm =
        Some(Command::new(Key::A, "Go".to_string()));
    let y = buttons_top(&bottom_screen) + 10;
    assert_eq!(sweep(&bottom_screen, y), [Touch::Key(Key::B), Touch::Key(Key::A)]);
    assert_eq!(touch(&bottom_screen, 100, y - 14), None);
    assert_eq!(touch(&bottom_screen, 100, 221), None);
    assert_eq!(touch(&bottom_screen, 5, y), None);
    let ticks = sample("browse-ask-extract");
    assert_eq!(sweep(&ticks, 176), [Key::B, Key::Y].map(Touch::Key));
    assert_eq!(touch(&ticks, 5, 176), None);
    let plain = sample("browse-ask-delete");
    assert_eq!(sweep(&plain, buttons_top(&plain) + 10), [Touch::Key(Key::B), Touch::Key(Key::Y)]);
}

#[test]
fn a_long_delete_offers_background_foreground_and_cancel() {
    let bottom_screen = sample("browse-ask-delete-long");
    let keys = sweep(&bottom_screen, buttons_top(&bottom_screen) + 10);
    for key in [Key::B, Key::X, Key::Y] {
        assert!(keys.contains(&Touch::Key(key)), "{key:?} in {keys:?}");
    }
    assert_eq!(keys.len(), 3);
}

#[test]
fn a_single_button_prompt_answers_across_that_button_only() {
    let bottom_screen = sample("browse-ask-repack");
    let y = buttons_top(&bottom_screen) + 10;
    assert_eq!(sweep(&bottom_screen, y), [Touch::Key(Key::B)]);
    assert_eq!(touch(&bottom_screen, 31, y), KEY(Key::B));
    assert_eq!(touch(&bottom_screen, 289, y), KEY(Key::B));
    assert_eq!(touch(&bottom_screen, 295, y), None);
    assert_eq!(touch(&bottom_screen, 160, y - 25), None);
}

#[test]
fn long_prompt_texts_stay_inside_the_sheet() {
    for name in ["browse-ask-repack-long", "browse-ask-delete-many", "browse-ask-delete-long"] {
        let canvas = bottom(&sample(name));
        assert_plain(&canvas, (293, 64, 10, 56), SHEET);
    }
    let canvas = bottom(&sample("browse-ask-extract-long"));
    assert_plain(&canvas, (295, 20, 8, 160), SHEET);
}

#[test]
fn the_storage_panel_dims_select_and_actions() {
    let bottom_screen = sample("storage");
    assert_eq!(sweep(&bottom_screen, 182), [Key::Left, Key::Down, Key::Right, Key::A].map(Touch::Key));
    assert_eq!(touch(&bottom_screen, 270, 182), KEY(Key::A));
    assert_eq!(touch(&bottom_screen, 200, 182), None);
    assert_eq!(touch(&bottom_screen, 200, 147), None);
    assert_eq!(touch(&bottom_screen, 270, 147), None);
    let busy = bottom(&sample("nand-folder"));
    let dimmed = bottom(&bottom_screen);
    assert_ne!(pixels(&busy, (161, 131, 119, 32)), pixels(&dimmed, (161, 131, 119, 32)));
    assert_ne!(pixels(&busy, (222, 166, 58, 32)), pixels(&dimmed, (222, 166, 58, 32)));
}

#[test]
fn the_game_card_panel_opens_a_3ds_card_only() {
    let card = sample("card-storage");
    assert_eq!(sweep(&card, 182), [Key::Left, Key::Down, Key::Right, Key::A].map(Touch::Key));
    assert_eq!((touch(&card, 200, 147), touch(&card, 270, 147), touch(&card, 10, 10)), (None, KEY(Key::X), None));
    assert_eq!(touch(&sample("card-storage-closed"), 270, 147), KEY(Key::X), "Options, though data is closed");
    let ds = sample("card-storage-ds");
    assert_eq!(sweep(&ds, 182), [Key::Left, Key::Down, Key::Right].map(Touch::Key));
    assert_eq!(touch(&ds, 270, 182), None);
    // The icon fills the preview room.
    let canvas = bottom(&card);
    assert!(pixels(&canvas, (18, 39, 58, 44)).iter().any(|pixel| *pixel != packed(PANEL)));
}

/// The rows a one-column page answers, top to bottom.
fn page_rows(bottom_screen: &BottomScreen) -> Vec<usize> {
    let mut rows: Vec<usize> = (30..215)
        .filter_map(|y| match touch(bottom_screen, 100, y) {
            Some(Touch::Row(i)) => Some(i),
            _ => None,
        })
        .collect();
    rows.dedup();
    rows
}

#[test]
fn the_card_actions_and_refusals_answer_each_way() {
    let actions = sample("card-actions");
    assert_eq!(page_rows(&actions), [0, 1, 2]);
    assert_eq!(touch(&actions, 10, 10), KEY(Key::B));
    for name in ["card-install-refused", "card-save-refused", "card-convert-refused"] {
        assert_eq!(sweep(&sample(name), 163), [Touch::Key(Key::B)], "{name}: Back alone");
    }
}

#[test]
fn inside_the_game_card_only_looking_and_copying_answer() {
    let save = sample("card-save");
    assert_eq!(touch(&save, 10, 10), KEY(Key::B));
    assert_eq!((touch(&save, 200, 147), touch(&save, 270, 147)), (KEY(Key::Y), KEY(Key::X)));
    assert_eq!((touch(&save, 200, 182), touch(&save, 270, 182)), (KEY(Key::Select), None));
    let options = sample("card-options");
    let cell = |i: i32| (8 + (i % 2) * 154 + 75, 32 + (i / 2) * 21 + 9);
    for i in 0..15 {
        let (x, y) = cell(i);
        let open = [0, 2, 10, 11, 12].contains(&i);
        assert_eq!(touch(&options, x, y), open.then_some(Touch::Row(i as usize)), "{i}");
    }
}

#[test]
fn an_arrow_keeps_clear_of_a_long_text() {
    let canvas = bottom(&sample("browse-grid-long"));
    // Fifth cell: long label, arrow, not dimmed.
    assert_plain(&canvas, (135, 76, 9, 17), PANEL);
    assert!(pixels(&canvas, (145, 76, 8, 17)).iter().any(|pixel| *pixel != packed(PANEL)));
    // Fifth cell of the app's Options: Delete, no arrow.
    let plain = bottom(&sample("browse-grid"));
    assert!(pixels(&plain, (145, 76, 8, 15)).iter().all(|pixel| *pixel == packed(PANEL)));
}

#[test]
fn the_text_viewer_answers_back_and_its_four_buttons() {
    for name in ["browse-text", "browse-text-loading", "browse-text-long"] {
        let bottom_screen = sample(name);
        assert_eq!(touch(&bottom_screen, 10, 10), KEY(Key::B), "{name}");
        assert_eq!(sweep(&bottom_screen, 182), [Key::Up, Key::Down, Key::Left, Key::Right].map(Touch::Key), "{name}");
        assert!(sweep(&bottom_screen, 70).is_empty() && sweep(&bottom_screen, 150).is_empty(), "{name}");
    }
    let canvas = bottom(&sample("browse-text-long"));
    assert_plain(&canvas, (303, 36, 8, 60), PANEL);
}

#[test]
fn text_rows_stay_left_of_the_scroll_thumb() {
    for name in ["browse-text", "browse-text-long"] {
        assert_plain(&top(&sample_top(name)), (379, 30, 5, 184), PANEL);
    }
}

#[test]
fn the_dump_page_answers_back_and_its_four_buttons() {
    for name in ["browse-dump", "browse-dump-end", "browse-dump-loading"] {
        let bottom_screen = sample(name);
        assert_eq!(touch(&bottom_screen, 10, 10), KEY(Key::B), "{name}");
        assert_eq!(sweep(&bottom_screen, 182), [Key::Up, Key::Down, Key::Left, Key::Right].map(Touch::Key), "{name}");
        assert!(sweep(&bottom_screen, 70).is_empty() && sweep(&bottom_screen, 150).is_empty(), "{name}");
    }
}

#[test]
fn dump_words_stay_on_the_page_left_of_the_thumb() {
    for name in ["browse-dump", "browse-dump-end", "browse-dump-part", "browse-dump-arm9"] {
        let canvas = top(&sample_top(name));
        assert_plain(&canvas, (373, 30, 11, 184), PANEL);
        assert!(pixels(&canvas, (20, 34, 340, 176)).iter().any(|pixel| *pixel != packed(PANEL)), "{name}");
    }
    let loading = top(&sample_top("browse-dump-loading"));
    assert!(pixels(&loading, (150, 110, 100, 20)).iter().any(|pixel| *pixel != packed(PANEL)));
}

#[test]
fn dump_rows_mirror_the_reader_counts() {
    let Top::Dump(page) = sample_top("browse-dump").body else { panic!("no dump page") };
    let Bottom::Pager(reader) = sample("browse-dump").body else { panic!("no reader") };
    assert_eq!((page.rows.total, page.rows.first), (reader.total, reader.first));
    // Processor, exception, process, title ID, then registers.
    assert!(matches!(&page.rows.rows[4], DumpRow::Words(words) if words.len() == DUMP_WORDS && words[0].name == "r0"));
}

#[test]
fn no_kind_wears_the_colour_that_marks_a_target() {
    for palette in palettes() {
        let files = [palette.folder_kind, palette.package_kind, palette.archive_kind, palette.picture_kind];
        let jobs = [palette.upload_job, palette.download_job, palette.install_job, palette.update_job];
        let others = [palette.game_card_kind, palette.check_job, palette.files_job];
        assert!(files.iter().chain(&jobs).chain(&others).all(|kind| *kind != palette.target));
    }
    // Marked archives: ticks in the target colour, icons not.
    let canvas = top(&sample_top("browse-delete"));
    for row in [3, 4] {
        let y = 51 + row * 20;
        assert!(pixels(&canvas, (8, y, 12, 20)).contains(&packed(ui::palette::DARK.target)), "row {row}");
        assert!(!pixels(&canvas, (27, y, 14, 20)).contains(&packed(ui::palette::DARK.target)), "row {row}");
        assert!(pixels(&canvas, (27, y, 14, 20)).contains(&packed(ui::palette::DARK.archive_kind)), "row {row}");
    }
}

#[test]
fn busy_summary_indicator_draws_accent_dot_in_strip_without_touching_rows() {
    let idle = sample_top("browse");
    let mut busy = idle.clone();
    files_list(&mut busy).is_busy = true;
    let (idle_canvas, busy_canvas) = (top(&idle), top(&busy));
    assert_ne!(pixels(&idle_canvas, (140, 20, 175, 28)), pixels(&busy_canvas, (140, 20, 175, 28)));
    assert!(pixels(&busy_canvas, (140, 20, 175, 28)).contains(&packed(ui::palette::DARK.accent)));
    assert_same(&idle_canvas, &busy_canvas, (0, 51, 400, 189));

    // Also stays clear of the search chip when searching.
    let mut searched_idle = sample_top("browse-search");
    let mut searched_busy = searched_idle.clone();
    files_list(&mut searched_idle).is_busy = false;
    files_list(&mut searched_busy).is_busy = true;
    let (s_idle, s_busy) = (top(&searched_idle), top(&searched_busy));
    assert_same(&s_idle, &s_busy, (272, 20, 128, 28));
    assert_ne!(pixels(&s_idle, (120, 20, 150, 28)), pixels(&s_busy, (120, 20, 150, 28)));
}
