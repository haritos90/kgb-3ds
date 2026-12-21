//! The backups list scrolls with its cursor.

use server::saves::Backup;
use server::storage::saves::Game;
use ui::model::{Key, Tab};
use ui::screens::MENU_ROWS;

use super::Read;
use crate::buttons::Buttons;
use crate::nav::tests::scrolled;
use crate::nav::{Frame, Keys};
use crate::tests::{Bench, answered};

/// More backups than the list shows at once.
const BACKUPS: usize = MENU_ROWS + 3;

fn press(bench: &mut Bench, key: Key) {
    let bit = Buttons::from(key);
    let keys = Keys::new(bit, bit, bit, (Buttons::empty(), 0), None);
    let frame = Frame::new(&bench.app, &bench.view);
    bench.nav.titles.backups_input(&frame, &keys);
}

#[test]
fn the_backups_list_keeps_its_scroll_while_the_cursor_climbs_back() {
    let mut bench = Bench::new("backups-scroll", Some(&answered()));
    bench.nav.tab = Tab::Titles;
    let game = Game { id: 7, name: "Quarry Hunters".into(), folder: "Quarry Hunters".into() };
    let backup = |at: usize| Backup { path: format!("/backups/{at}"), made: 1_000 + at as u64, bytes: 10, info: None };
    bench.nav.titles.backups.known = Some(Read { game: game.id, backups: (0..BACKUPS).map(backup).collect() });
    bench.nav.titles.backups.game = Some(game);
    for _ in 0..=MENU_ROWS {
        press(&mut bench, Key::Down);
    }
    let frame = Frame::new(&bench.app, &bench.view);
    let (first, shift, at) = scrolled(&bench.nav.titles.backups_bottom(&frame));
    assert!(first > 0 && at + 1 == MENU_ROWS, "the cursor rides the bottom line");
    press(&mut bench, Key::Up);
    let frame = Frame::new(&bench.app, &bench.view);
    assert_eq!(scrolled(&bench.nav.titles.backups_bottom(&frame)), (first, shift, at - 1));
}
