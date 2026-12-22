//! Every tab opened and used while the guard is armed.

use std::time::Instant;

use server::platform::Media;
use server::state::{Unfinished, Which};
use ui::model::{Key, Tab, Top, Touch};

use super::{SAMPLE_LINK, open_tab, wait_until};
use crate::remote::Source;
use crate::tests::Bench;

/// Whether the Store lists as many rows as `wanted`.
fn lists_games(bench: &mut Bench, wanted: usize) -> bool {
    bench.nav.tick(&bench.app, true);
    matches!(bench.screens().0.body, Top::Store(list) if list.rows.total == wanted)
}

/// Browses both sections, marks a game, and reads its Details.
fn tour_store(bench: &mut Bench) {
    open_tab(bench, Tab::Store);
    wait_until(|| lists_games(bench, 1), "homebrew table");
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::B);
    bench.press(Key::Select);
    wait_until(
        || {
            bench.app.tick_homebrew(false, Instant::now());
            lists_games(bench, 2)
        },
        "games table and its index",
    );
    bench.press(Key::X);
    bench.press(Key::A);
    bench.tap(Touch::Filter(3));
    wait_until(|| lists_games(bench, 1), "game on Play later");
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::B);
    bench.press(Key::X);
    bench.press(Key::A);
    wait_until(|| lists_games(bench, 0), "game off Play later");
}

/// Exercises Home, Activity, Titles, Store, Files, Music and System.
pub fn tour_tabs(bench: &mut Bench, undo_id: u32) {
    open_tab(bench, Tab::Home);
    bench.screens();
    bench.press(Key::Y);
    bench.screens();
    bench.press(Key::B);
    bench.nav.typed(&bench.app, Some(SAMPLE_LINK.into()));
    bench.screens();

    bench.app.state.list_unfinished(Unfinished {
        id: "part-1".into(),
        link: SAMPLE_LINK.into(),
        name: "sample.cia".into(),
        held: 0,
        total: 100,
        size: 16,
        full: Some(SAMPLE_LINK.into()),
    });
    open_tab(bench, Tab::Activity);
    bench.screens();
    bench.app.delete_download("part-1".into());
    bench.app.cancel(Which::Every, Source::Console);
    assert!(undo_id > 0);

    bench.list_titles([0x0004_0000_0000_0100], Media::Sd);
    open_tab(bench, Tab::Titles);
    wait_until(
        || matches!(bench.screens().0.body, Top::Titles(panel) if panel.rows.rows.len() >= 2),
        "homebrew scan lane",
    );
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::B);

    tour_store(bench);

    for tab in [Tab::Files, Tab::Music, Tab::System] {
        open_tab(bench, tab);
        bench.screens();
    }
    // Exercise Music views, favorites, and playlist edits under guard.
    open_tab(bench, Tab::Music);
    wait_until(
        || {
            bench.nav.tick(&bench.app, true);
            matches!(bench.screens().0.body, Top::Files(_))
        },
        "music folder ready",
    );
    bench.press(Key::X);
    bench.press(Key::A);
    bench.tap(Touch::Filter(1));
    wait_until(
        || {
            bench.nav.tick(&bench.app, true);
            matches!(bench.screens().0.body, Top::Files(_))
        },
        "library index ready",
    );
    bench.tap(Touch::Filter(2));
    bench.screens();
    bench.tap(Touch::Filter(3));
    bench.screens();
    bench.press(Key::A);
    bench.nav.tick(&bench.app, true);
    bench.screens();
    bench.press(Key::B);
    bench.screens();
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.nav.typed(&bench.app, Some("Chill".into()));
    bench.nav.tick(&bench.app, true);
    bench.screens();
    open_tab(bench, Tab::System);
    bench.screens();
}
