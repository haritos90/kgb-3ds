//! Pointers mark the selected row and the open tab.
#![expect(clippy::unwrap_used, reason = "a failure here stops the run")]

mod support;

use support::*;
use ui::Canvas;
use ui::palette::{Theme, ThemePalette};
use ui::screens::{BOTTOM, TOP, draw_bottom, draw_top};

/// Half the pointer's height, which is also its width.
const POINTER_HALF: i32 = 4;
/// Rows a pointer may take: top lists, touch menus.
const LIST_ROWS: (i32, i32) = (51, 222);
const MENU_ROWS: (i32, i32) = (32, 202);
/// The tabs' top; the open tab's mark: half width, rows.
const TABS_TOP: i32 = 202;
const MARK_HALF: i32 = 4;
const MARK_ROWS: i32 = 4;

/// A sample, its selected row, and which screen.
struct Selected {
    name: &'static str,
    row: Area,
    is_top: bool,
}

const SELECTED: [Selected; 4] = [
    Selected { name: "titles-list", row: (0, 151, 400, 20), is_top: true },
    Selected { name: "browse", row: (0, 151, 400, 20), is_top: true },
    Selected { name: "settings", row: (6, 172, 296, 26), is_top: false },
    Selected { name: "system", row: (6, 32, 308, 26), is_top: false },
];

/// The same rows, lit by a held A.
const LIT: [Selected; 2] = [
    Selected { name: "browse-held-a", row: (0, 151, 400, 20), is_top: true },
    Selected { name: "settings-held-a", row: (6, 172, 296, 26), is_top: false },
];

fn drawn(selected: &Selected, theme: Theme) -> Canvas {
    let (w, h) = if selected.is_top { TOP } else { BOTTOM };
    let mut canvas = Canvas::new(w, h);
    canvas.set_palette(theme.palette());
    if selected.is_top {
        draw_top(&mut canvas, &sample_top(selected.name));
    } else {
        draw_bottom(&mut canvas, &sample(selected.name));
    }
    canvas
}

/// A right-pointing triangle's pixels at `row`'s left end.
fn pointer((x, y, _, h): Area) -> Vec<(i32, i32)> {
    let middle = y + h / 2;
    let rows = (0..POINTER_HALF).flat_map(|i| [(i, middle - POINTER_HALF + i), (i, middle + POINTER_HALF - 1 - i)]);
    let mut at: Vec<(i32, i32)> = rows.flat_map(|(i, row)| (0..=i).map(move |dx| (x + dx, row))).collect();
    at.sort_unstable();
    at
}

/// Pixels of `color` where a pointer at `x` could lie.
fn marked(canvas: &Canvas, x: i32, (top, bottom): (i32, i32), color: u32) -> Vec<(i32, i32)> {
    let strip = (x..x + POINTER_HALF).flat_map(|column| (top..bottom).map(move |row| (column, row)));
    let mut at: Vec<(i32, i32)> = strip.filter(|(column, row)| canvas.pixel(*column, *row) == packed(color)).collect();
    at.sort_unstable();
    at
}

fn rows(selected: &Selected) -> (i32, i32) {
    if selected.is_top { LIST_ROWS } else { MENU_ROWS }
}

#[test]
fn the_pointer_marks_the_selected_row_alone() {
    for theme in Theme::ALL {
        for selected in &SELECTED {
            let found = marked(&drawn(selected, theme), selected.row.0, rows(selected), theme.palette().chosen);
            assert_eq!(found, pointer(selected.row), "{theme:?} {}", selected.name);
        }
    }
}

#[test]
fn a_lit_row_points_in_the_lit_ink() {
    for theme in Theme::ALL {
        for selected in &LIT {
            // The lit ink may match the ground: look nearby.
            let (x, y, _, h) = selected.row;
            let around = (y + h / 2 - POINTER_HALF - 1, y + h / 2 + POINTER_HALF + 1);
            let found = marked(&drawn(selected, theme), x, around, theme.palette().on_warning);
            assert_eq!(found, pointer(selected.row), "{theme:?} {}", selected.name);
        }
    }
}

#[test]
fn a_mark_tops_the_open_tab_alone() {
    for theme in Theme::ALL {
        let ink = packed(theme.palette().open_tab_text);
        for (name, open) in [
            ("home", 0),
            ("titles-panel", 1),
            ("browse-panel", 2),
            ("music-list", 3),
            ("store-panel", 4),
            ("store-games-card", 5),
            ("settings", 6),
        ] {
            let canvas = drawn(&Selected { name, row: (0, 0, 0, 0), is_top: false }, theme);
            let middle = TAB_MIDDLES[open];
            let tops: Vec<i32> = TAB_MIDDLES.into_iter().filter(|x| canvas.pixel(*x, TABS_TOP) == ink).collect();
            assert_eq!(tops, [middle], "{theme:?} {name}");
            for i in 0..MARK_ROWS {
                let y = TABS_TOP + i;
                let row: Vec<bool> =
                    (middle - MARK_HALF - 1..=middle + MARK_HALF + 1).map(|x| canvas.pixel(x, y) == ink).collect();
                let want: Vec<bool> =
                    (-MARK_HALF - 1..=MARK_HALF + 1).map(|dx: i32| dx.abs() <= MARK_HALF - i).collect();
                assert_eq!(row, want, "{theme:?} {name}: row {i}");
            }
        }
    }
}
