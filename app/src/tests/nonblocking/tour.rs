//! Every tab opened and used while the guard is armed.

use std::fmt::Write as _;
use std::time::Instant;

use server::bytes::hex;
use server::homebrew::fetch::DATA_BASE;
use server::platform::{Fs, Media};
use server::state::{Unfinished, Which};
use server::storage::RELEASES_FILE;
use sha2::{Digest, Sha256};
use ui::model::{Bottom, Key, Tab, Top, Touch};

use super::{SAMPLE_LINK, has_prompt, open_tab, wait_until};
use crate::nav::tests::{answer, finish_typing};
use crate::remote::Source;
use crate::tests::{Bench, Fake, Served, row, table_signer, table_site, write_note};
use crate::whole::FsExt;

/// Whether the Store lists as many rows as `wanted`.
fn lists_games(bench: &mut Bench, wanted: usize) -> bool {
    bench.nav.tick(&bench.app, true);
    matches!(bench.screens().0.body, Top::Store(list) if list.rows.total == wanted)
}

/// Three apps: two outdated, one placed by the Store.
pub fn stock_store(sd: &dyn Fs, fake: &mut Fake) {
    let (mut rows, mut site) = (row("Anvil", "1.0", "F7A01", ""), Served::new());
    for (name, released) in [("Able", "2099-02-01"), ("Birch", "2099-01-01")] {
        let file = format!("/3ds/{name}.3dsx");
        let from = "https://files.example.com/app.3dsx";
        let details = format!("script\t{name}.3dsx\nstep\tdownloadFile\tfile\t{from}\toutput\t{file}\n");
        let at = hex(&Sha256::digest(&details))[..32].to_string();
        writeln!(rows, "{name}\t2.0\t{released}\t\t{file}\tPat\tapp\tmit\t4\tA test.\t{at}\t").unwrap();
        site.push((format!("{DATA_BASE}/apps/{at}.tsv"), details.into_bytes()));
        sd.write_all(&file, b"3DSX").unwrap();
    }
    write_note(sd, "run\t\tAble\tAble.3dsx\tv1\t2026-01-01\t5\n+\t/3ds/Able.3dsx\n");
    sd.write_all(RELEASES_FILE, &table_site(&rows, &table_signer()).last().unwrap().1).unwrap();
    fake.serve(site);
}

/// Opens and closes the sheet of each Options row.
fn tour_sheets(bench: &mut Bench) {
    for label in ["Update", "Update all", "Remove"] {
        bench.press(Key::A);
        let Bottom::Menu(menu) = bench.screens().1.body else { panic!("not Options") };
        let at = menu.rows.rows.iter().position(|row| row.name == label).expect(label);
        bench.tap(Touch::Row(at));
        let is_read = |bench: &mut Bench| {
            bench.nav.tick(&bench.app, true);
            bench.screens().1.prompt.is_some_and(|sheet| sheet.confirm.is_some())
        };
        wait_until(|| is_read(bench), label);
        bench.press(Key::B);
        assert!(!has_prompt(bench), "{label}");
    }
}

/// Chooses Options' row `at`.
fn choose_row(bench: &mut Bench, at: usize) {
    bench.press(Key::A);
    bench.screens();
    bench.tap(Touch::Row(at));
    bench.screens();
}

/// Browses both sections, marks a game, and reads its Details.
fn tour_store(bench: &mut Bench) {
    open_tab(bench, Tab::Homebrew);
    wait_until(|| lists_games(bench, 3), "homebrew table");
    choose_row(bench, 0);
    bench.press(Key::B);
    bench.press(Key::B);
    bench.press(Key::X);
    bench.screens();
    bench.press(Key::B);
    tour_sheets(bench);
    open_tab(bench, Tab::Store);
    wait_until(
        || {
            bench.app.tick_homebrew(false, Instant::now());
            lists_games(bench, 2)
        },
        "games table and its index",
    );
    choose_row(bench, 1);
    bench.tap(Touch::Filter(3));
    wait_until(|| lists_games(bench, 1), "game on Play later");
    choose_row(bench, 0);
    bench.press(Key::B);
    bench.press(Key::B);
    choose_row(bench, 1);
    wait_until(|| lists_games(bench, 0), "game off Play later");
}

/// Exercises Home, Titles, Store, Files, Music and System.
pub fn tour_tabs(bench: &mut Bench, undo_id: u32) {
    open_tab(bench, Tab::Home);
    bench.screens();
    bench.press(Key::Y);
    bench.screens();
    answer(bench, Key::Y);
    finish_typing(bench, SAMPLE_LINK);
    bench.screens();
    bench.press(Key::B);

    bench.app.state.list_unfinished(Unfinished {
        id: "part-1".into(),
        link: SAMPLE_LINK.into(),
        name: "sample.cia".into(),
        held: 0,
        total: 100,
        size: 16,
        full: Some(SAMPLE_LINK.into()),
    });
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens();
    bench.press(Key::B);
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
    finish_typing(bench, "Chill");
    bench.nav.tick(&bench.app, true);
    bench.screens();
    open_tab(bench, Tab::System);
    bench.screens();
}
