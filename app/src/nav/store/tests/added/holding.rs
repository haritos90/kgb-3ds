//! The largest and the strangest stores the reader takes.

use server::store::unistore::MOST_APPS;

use super::*;

/// What an open store may hold, by its rows' length.
const PLAIN_BYTES: usize = 1 << 20;
const LONG_BYTES: usize = 2 << 20;
/// What eight stores keep once another section shows.
const LEFT_BYTES: usize = 8 << 10;

/// As many apps as fit, `tail` in each name.
fn full(tail: &str) -> Vec<Sold> {
    (0..MOST_APPS).map(|at| Sold { name: format!("App {at:04}{tail}"), ..sold("Moth Radio") }).collect()
}

#[test]
fn a_full_store_holds_little_and_nothing_of_it_once_left() {
    for (test, tail, most) in [("plain", String::new(), PLAIN_BYTES), ("long", " x".repeat(70), LONG_BYTES)] {
        let mut bench = shop(&format!("added-full-{test}"), &[]);
        serve(&bench, LINK, shelf(SHELF, 2, &full(&tail)));
        option(&mut bench, "Check now");
        settle(&mut bench);
        assert_eq!(added(&mut bench).list.rows.total, MOST_APPS);
        bench.press(Key::Up);
        assert_eq!(added(&mut bench).list.rows.cursor, Some(STORE_LAST_ROW), "the last row is reached at once");
        let [open, _] = bench.nav.store.added.bytes();
        assert!(open < most, "{test}: {open} bytes");
        bench.press(Key::Select);
        settle(&mut bench);
        let [open, left] = bench.nav.store.added.bytes();
        assert_eq!(open, 0);
        assert!(left < LEFT_BYTES, "{test}: {left} bytes left");
    }
}

const STORE_LAST_ROW: usize = ui::screens::STORE_LIST_ROWS - 1;

/// Letters outside Latin, and the longest names.
#[test]
fn strange_names_reach_every_screen() {
    let long = "Very ".repeat(48);
    let names = ["Лампа и море", "灯台の猫", "منارة", "Żółw Émile", long.trim_end()];
    let apps = names.map(|name| Sold { scripts: fetching("a.3dsx", "a.3dsx", "%3DSX%/a.3dsx"), ..sold(name) });
    let mut bench = shop("added-strange", &[]);
    serve(&bench, LINK, shelf(&"Полка ".repeat(20), 2, &apps));
    option(&mut bench, "Check now");
    settle(&mut bench);
    let shown: Vec<String> = rows(&mut bench).into_iter().map(|row| row.name).collect();
    assert_eq!(shown.len(), names.len());
    for name in &shown {
        go_to(&mut bench, name);
        assert!(names.contains(&name.as_str()), "{name}");
        drawn(&mut bench);
        option(&mut bench, "Details");
        drawn(&mut bench);
        bench.press(Key::A);
        assert_eq!(prompt(&mut bench).title, "Install?");
        drawn(&mut bench);
        bench.press(Key::B);
        leave(&mut bench);
    }
    sections(&mut bench);
    drawn(&mut bench);
}
