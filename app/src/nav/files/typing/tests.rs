//! Non-blocking rename, new folder/file, GoTo and chooser tests.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use server::config::Layout;
use ui::model::{Key, Tab, Touch};

use crate::app::App;
use crate::buttons::Buttons;
use crate::nav::files::actions::Action;
use crate::nav::files::chooser::Chose;
use crate::nav::files::{self};
use crate::nav::tests::{answer, choose, confirm, finish_typing, listed};
use crate::nav::{Frame, Keys};
use crate::tests::{Bench, Fake, SpyFs, answered, card, wait_until};
use crate::whole::FsExt;

fn spy_files(name: &str) -> (Bench, Arc<SpyFs>) {
    let inner = card(name);
    let spy = SpyFs::new(inner);
    let fake = Arc::new(Fake::new());
    let app = App::new(fake.clone(), spy.clone());
    app.update_settings(|settings| *settings = answered());
    let mut bench = Bench::with(app, fake);
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    (bench, spy)
}

/// Draws frames until `ready`.
fn draw_until(bench: &mut Bench, mut ready: impl FnMut(&mut Bench) -> bool, what: &str) {
    wait_until(
        || {
            bench.screens();
            ready(bench)
        },
        what,
    );
}

/// Whether the cursor stands on the listed `name`.
fn is_chosen(bench: &mut Bench, name: &str) -> bool {
    listed(bench).iter().any(|row| row == name) && bench.nav.files.cursor_name().as_deref() == Some(name)
}

#[test]
fn rename_new_folder_and_new_file_run_off_the_main_thread() {
    let main = std::thread::current().id();
    let (mut bench, spy) = spy_files("files-entry-off-thread");
    bench.app.sd.write_all("/a.txt", b"data").unwrap();
    bench.nav.files.reload();
    bench.screens();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    // New folder runs off-thread and selects the new folder.
    choose(&mut bench, "a.txt", Action::New);
    confirm(&mut bench);
    spy.clear();
    let held = bench.fake.lane_pause.hold();
    finish_typing(&mut bench, "fresh");
    assert!(spy.calls().iter().all(|call| call.op != "mkdir"), "mkdir ran on main thread");
    drop(held);
    draw_until(&mut bench, |bench| is_chosen(bench, "fresh"), "new folder never chosen");
    assert!(spy.calls().iter().any(|call| call.op == "mkdir" && call.thread != main));
    // New file runs off-thread and selects the new file.
    choose(&mut bench, "a.txt", Action::New);
    answer(&mut bench, Key::X);
    spy.clear();
    let held = bench.fake.lane_pause.hold();
    finish_typing(&mut bench, "empty.txt");
    assert!(spy.calls().iter().all(|call| call.op != "create"), "create ran on main thread");
    drop(held);
    draw_until(&mut bench, |bench| is_chosen(bench, "empty.txt"), "new file never chosen");
    assert!(spy.calls().iter().any(|call| call.op == "create" && call.thread != main));
    // Rename runs off-thread and selects the renamed item.
    choose(&mut bench, "a.txt", Action::Rename);
    spy.clear();
    let held = bench.fake.lane_pause.hold();
    finish_typing(&mut bench, "renamed.txt");
    assert!(spy.calls().iter().all(|call| call.op != "rename"), "rename ran on main thread");
    drop(held);
    draw_until(&mut bench, |bench| is_chosen(bench, "renamed.txt"), "rename never chosen");
    assert!(spy.calls().iter().any(|call| call.op == "rename" && call.thread != main));
    // Leaving the folder mid-create does not hijack cursor elsewhere.
    choose(&mut bench, "renamed.txt", Action::New);
    confirm(&mut bench);
    let held = bench.fake.lane_pause.hold();
    finish_typing(&mut bench, "late");
    bench.nav.files.open_folder("/fresh".into());
    drop(held);
    draw_until(&mut bench, |bench| bench.nav.files.dir == "/fresh" && bench.app.sd.stat("/late").is_ok(), "late mkdir");
    assert_eq!(bench.nav.files.dir, "/fresh");
}

#[test]
fn go_to_runs_off_thread_and_discards_stale_navigation() {
    let main = std::thread::current().id();
    let (mut bench, spy) = spy_files("files-goto-off-thread");
    bench.app.sd.mkdirs("/box").unwrap();
    bench.app.sd.mkdirs("/other").unwrap();
    bench.app.sd.write_all("/box/in.txt", b"x").unwrap();
    bench.app.sd.write_all("/other/note.txt", b"y").unwrap();
    bench.nav.files.reload();
    bench.screens();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    choose(&mut bench, "box", Action::GoTo);
    spy.clear();
    let held = bench.fake.lane_pause.hold();
    finish_typing(&mut bench, "/box");
    assert!(spy.calls().iter().all(|call| call.op != "stat"), "GoTo stated on main thread");
    drop(held);
    draw_until(&mut bench, |bench| bench.nav.files.dir == "/box", "GoTo never opened /box");
    assert!(spy.calls().iter().any(|call| call.op == "stat" && call.path == "/box" && call.thread != main));
    // Stale GoTo arriving before sync() does not override manual open.
    choose(&mut bench, "in.txt", Action::GoTo);
    let held = bench.fake.lane_pause.hold();
    finish_typing(&mut bench, "/");
    bench.nav.files.open_folder("/other".into());
    drop(held);
    bench.fake.workers.settle();
    draw_until(&mut bench, |bench| bench.nav.files.dir == "/other", "manual open never finished");
    assert_eq!(bench.nav.files.dir, "/other", "stale GoTo overrode queued manual open");
    // Stale GoTo arriving after manual open finishes is also discarded.
    choose(&mut bench, "note.txt", Action::GoTo);
    let held = bench.fake.lane_pause.hold();
    finish_typing(&mut bench, "/");
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    bench.nav.files.open_folder("/box".into());
    draw_until(&mut bench, |bench| bench.nav.files.dir == "/box", "manual /box open never finished");
    assert_eq!(bench.nav.files.dir, "/box");
    drop(held);
    bench.fake.workers.settle();
    bench.screens();
    assert_eq!(bench.nav.files.dir, "/box", "late GoTo hijacked completed navigation");
    // Stale missing GoTo logs and toasts nothing.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    choose(&mut bench, "in.txt", Action::GoTo);
    let held = bench.fake.lane_pause.hold();
    finish_typing(&mut bench, "/ghost-dir");
    bench.nav.files.open_folder("/other".into());
    drop(held);
    bench.fake.workers.settle();
    draw_until(&mut bench, |bench| bench.nav.files.dir == "/other", "open after missing GoTo");
    assert!(bench.toast().is_none(), "stale missing GoTo raised a toast");
    let logged = bench.app.state.with_log_since(0, |mut fresh| {
        fresh.lines.any(|line| line.text(ui::Language::DEFAULT.locale()).contains("/ghost-dir"))
    });
    assert!(!logged, "stale missing GoTo logged FolderMissing");
}

#[test]
fn a_new_folder_lands_where_it_was_asked_for() {
    let (mut bench, _) = spy_files("files-new-lands");
    bench.app.sd.mkdirs("/box").unwrap();
    bench.app.sd.write_all("/a.txt", b"data").unwrap();
    bench.nav.files.reload();
    bench.screens();
    choose(&mut bench, "a.txt", Action::New);
    confirm(&mut bench);
    bench.nav.files.open_folder("/box".into());
    draw_until(&mut bench, |bench| bench.nav.files.dir == "/box", "the other folder");
    finish_typing(&mut bench, "fresh");
    bench.fake.workers.settle();
    assert!(bench.app.sd.stat("/fresh").is_ok() && bench.app.sd.stat("/box/fresh").is_err());
}

#[test]
fn folder_chooser_resolves_nearest_parent_off_thread() {
    let main = std::thread::current().id();
    let (bench, spy) = spy_files("files-chooser-off-thread");
    bench.app.sd.mkdirs("/music/albums").unwrap();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    spy.clear();
    let held = bench.fake.lane_pause.hold();
    let mut chooser = files::State::chooser(&bench.app, Layout::default(), "/music/missing/deep");
    assert!(spy.calls().is_empty(), "chooser::nearest stated on main thread: {:?}", spy.calls());
    let frame = Frame::new(&bench.app, &bench.view);
    let press = |key: Key| {
        let bit = Buttons::from(key);
        Keys::new(bit, bit, bit, (Buttons::empty(), 0), None)
    };
    // While resolving, Y does not prematurely return root.
    assert!(matches!(chooser.choose_input(&frame, &press(Key::Y)), Chose::Stay));
    drop(held);
    wait_until(
        || {
            chooser.prepare(&Frame::new(&bench.app, &bench.view));
            chooser.is_listed && chooser.dir == "/music"
        },
        "chooser never opened nearest folder",
    );
    let stats: Vec<_> = spy.calls().into_iter().filter(|call| call.op == "stat").collect();
    assert!(!stats.is_empty() && stats.iter().all(|call| call.thread != main), "{stats:?}");
    assert_eq!(chooser.dir, "/music");
    // B closes immediately even while nearest is paused off-thread.
    let held = bench.fake.lane_pause.hold();
    let mut cancelling = files::State::chooser(&bench.app, Layout::default(), "/music/missing/deep");
    let frame = Frame::new(&bench.app, &bench.view);
    assert!(matches!(cancelling.choose_input(&frame, &press(Key::B)), Chose::Closed));
    drop(held);
}
