//! A listed program's Delete reads and changes the card off-thread.

use std::thread;

use server::platform::Media;
use server::storage::RELEASES_FILE;
use ui::Label;
use ui::model::{Bottom, Key, Tab, Top, Touch};

use super::{guarded_bench, has_prompt, open_tab, wait_until};
use crate::language;
use crate::tests::{Bench, row, table_of};
use crate::whole::FsExt;

const PROGRAM: &str = "/3ds/tool/tool.3dsx";
const EXTRA: &str = "/tool.dat";

#[test]
fn a_listed_program_is_asked_about_and_deleted_off_the_main_thread() {
    let mut bench = guarded_bench("nonblocking-listed-program", |sd, _| {
        sd.mkdirs("/3ds/tool").unwrap();
        sd.write_all(PROGRAM, b"3DSX").unwrap();
        sd.write_all(EXTRA, b"data").unwrap();
        let app = row("Tool", "v1.0", "", "%3DSX%/tool/tool.3dsx|/tool.dat");
        sd.write_all(RELEASES_FILE, table_of(&app).as_bytes()).unwrap();
    });
    bench.app.should_serve = false;
    bench.list_titles([], Media::Sd);
    bench.fake.guard.arm();
    open_tab(&mut bench, Tab::Titles);
    wait_until(
        || matches!(bench.screens().0.body, Top::Titles(list) if list.rows.rows.len() >= 2),
        "homebrew scan lane",
    );
    bench.press(Key::Down);
    bench.press(Key::A);
    let rows = |bench: &mut Bench| match bench.screens().1.body {
        Bottom::Menu(menu) => menu.rows.rows.len(),
        _ => 0,
    };
    wait_until(|| rows(&mut bench) > 0, "the program's menu");
    // Delete is the menu's last row.
    let last = rows(&mut bench) - 1;
    bench.tap(Touch::Row(last));
    wait_until(
        || {
            bench.nav.tick(&bench.app, true);
            has_prompt(&mut bench)
        },
        "the plan read on a worker",
    );
    let asked = bench.screens().1.prompt.expect("a prompt");
    let button = asked.confirm.as_ref().map(|button| button.label.clone());
    assert_eq!((asked.lines.len(), button), (2, Some(language::string(Label::ButtonDelete))));
    // A new question ignores its button for a moment.
    wait_until(
        || {
            bench.press(Key::Y);
            !has_prompt(&mut bench)
        },
        "the answer",
    );
    let sd = bench.app.sd.clone();
    #[expect(clippy::disallowed_methods, reason = "host test spawns helper thread")]
    let gone = thread::spawn(move || {
        wait_until(|| sd.stat(PROGRAM).is_err() && sd.stat(EXTRA).is_err(), "both files to go");
    });
    wait_until(
        || {
            bench.app.tick(false);
            bench.screens();
            gone.is_finished()
        },
        "the removal lane",
    );
    gone.join().unwrap();
    bench.fake.guard.disarm();
}
