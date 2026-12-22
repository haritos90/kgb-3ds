//! Non-blocking rename, new folder/file, GoTo and chooser tests.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::config::Layout;
use ui::model::{Key, Tab, Touch};

use crate::app::App;
use crate::buttons::Buttons;
use crate::nav::files::actions::Action;
use crate::nav::files::chooser::Chose;
use crate::nav::files::{self};
use crate::nav::tests::{answer, choose, confirm, listed};
use crate::nav::{Flow, Frame, Keys, Nav};
use crate::tests::{Bench, Fake, SpyFs, answered, card};
use crate::view::View;
use crate::whole::FsExt;

const LIMIT: Duration = Duration::from_secs(5);

fn spy_files(name: &str) -> (Bench, Arc<SpyFs>) {
    let inner = card(name);
    let spy = SpyFs::new(inner);
    let fake = Arc::new(Fake::new());
    let app = App::new(fake.clone(), spy.clone());
    app.update_settings(|settings| *settings = answered());
    app.state.show_screens(true);
    let mut bench = Bench { view: View::new(app.plat.as_ref()), nav: Nav::starting(&app), app, fake };
    bench.tap(Touch::Tab(Tab::Files));
    bench.screens();
    (bench, spy)
}

fn wait_until(bench: &mut Bench, mut ready: impl FnMut(&mut Bench) -> bool, what: &str) {
    let deadline = Instant::now() + LIMIT;
    while !ready(bench) {
        assert!(Instant::now() < deadline, "{what}");
        bench.screens();
        std::thread::sleep(Duration::from_millis(2));
    }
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
    assert!(matches!(confirm(&mut bench), Flow::Type(_)));
    spy.clear();
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    bench.nav.typed(&bench.app, Some("fresh".into()));
    assert!(spy.calls().iter().all(|call| call.op != "mkdir"), "mkdir ran on main thread");
    drop(held);
    wait_until(&mut bench, |bench| listed(bench).iter().any(|name| name == "fresh"), "new folder never listed");
    assert!(spy.calls().iter().any(|call| call.op == "mkdir" && call.thread != main));
    assert_eq!(bench.nav.files.cursor_name().as_deref(), Some("fresh"));
    // New file runs off-thread and selects the new file.
    choose(&mut bench, "a.txt", Action::New);
    assert!(matches!(answer(&mut bench, Key::X), Flow::Type(_)));
    spy.clear();
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    bench.nav.typed(&bench.app, Some("empty.txt".into()));
    assert!(spy.calls().iter().all(|call| call.op != "create"), "create ran on main thread");
    drop(held);
    wait_until(&mut bench, |bench| listed(bench).iter().any(|name| name == "empty.txt"), "new file never listed");
    assert!(spy.calls().iter().any(|call| call.op == "create" && call.thread != main));
    assert_eq!(bench.nav.files.cursor_name().as_deref(), Some("empty.txt"));
    // Rename runs off-thread and selects the renamed item.
    assert!(matches!(choose(&mut bench, "a.txt", Action::Rename), Flow::Type(_)));
    spy.clear();
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    bench.nav.typed(&bench.app, Some("renamed.txt".into()));
    assert!(spy.calls().iter().all(|call| call.op != "rename"), "rename ran on main thread");
    drop(held);
    wait_until(&mut bench, |bench| listed(bench).iter().any(|name| name == "renamed.txt"), "rename never listed");
    assert!(spy.calls().iter().any(|call| call.op == "rename" && call.thread != main));
    assert_eq!(bench.nav.files.cursor_name().as_deref(), Some("renamed.txt"));
    // Leaving the folder mid-create does not hijack cursor elsewhere.
    choose(&mut bench, "renamed.txt", Action::New);
    assert!(matches!(confirm(&mut bench), Flow::Type(_)));
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    bench.nav.typed(&bench.app, Some("late".into()));
    bench.nav.files.open_folder("/fresh".into());
    drop(held);
    wait_until(&mut bench, |bench| bench.nav.files.dir == "/fresh" && bench.app.sd.stat("/late").is_ok(), "late mkdir");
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
    assert!(matches!(choose(&mut bench, "box", Action::GoTo), Flow::Type(_)));
    spy.clear();
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    bench.nav.typed(&bench.app, Some("/box".into()));
    assert!(spy.calls().iter().all(|call| call.op != "stat"), "GoTo stated on main thread");
    drop(held);
    wait_until(&mut bench, |bench| bench.nav.files.dir == "/box", "GoTo never opened /box");
    assert!(spy.calls().iter().any(|call| call.op == "stat" && call.path == "/box" && call.thread != main));
    // Stale GoTo arriving before sync() does not override manual open.
    assert!(matches!(choose(&mut bench, "in.txt", Action::GoTo), Flow::Type(_)));
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    bench.nav.typed(&bench.app, Some("/".into()));
    bench.nav.files.open_folder("/other".into());
    drop(held);
    std::thread::sleep(Duration::from_millis(25));
    wait_until(&mut bench, |bench| bench.nav.files.dir == "/other", "manual open never finished");
    assert_eq!(bench.nav.files.dir, "/other", "stale GoTo overrode queued manual open");
    // Stale GoTo arriving after manual open finishes is also discarded.
    assert!(matches!(choose(&mut bench, "note.txt", Action::GoTo), Flow::Type(_)));
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    bench.nav.typed(&bench.app, Some("/".into()));
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
    bench.nav.files.open_folder("/box".into());
    wait_until(&mut bench, |bench| bench.nav.files.dir == "/box", "manual /box open never finished");
    assert_eq!(bench.nav.files.dir, "/box");
    drop(held);
    std::thread::sleep(Duration::from_millis(25));
    bench.screens();
    assert_eq!(bench.nav.files.dir, "/box", "late GoTo hijacked completed navigation");
    // Stale missing GoTo logs and toasts nothing.
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    assert!(matches!(choose(&mut bench, "in.txt", Action::GoTo), Flow::Type(_)));
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    bench.nav.typed(&bench.app, Some("/ghost-dir".into()));
    bench.nav.files.open_folder("/other".into());
    drop(held);
    std::thread::sleep(Duration::from_millis(25));
    wait_until(&mut bench, |bench| bench.nav.files.dir == "/other", "open after missing GoTo");
    assert!(bench.toast().is_none(), "stale missing GoTo raised a toast");
    let logged = bench.app.state.with_log_since(0, |mut fresh| {
        fresh.lines.any(|line| line.text(ui::Language::DEFAULT.locale()).contains("/ghost-dir"))
    });
    assert!(!logged, "stale missing GoTo logged FolderMissing");
}

#[test]
fn folder_chooser_resolves_nearest_parent_off_thread() {
    let main = std::thread::current().id();
    let (bench, spy) = spy_files("files-chooser-off-thread");
    bench.app.sd.mkdirs("/music/albums").unwrap();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    spy.clear();
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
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
    let deadline = Instant::now() + LIMIT;
    while !chooser.is_listed || chooser.dir != "/music" {
        assert!(Instant::now() < deadline, "chooser never opened nearest folder");
        chooser.prepare(&Frame::new(&bench.app, &bench.view));
        std::thread::sleep(Duration::from_millis(2));
    }
    let stats: Vec<_> = spy.calls().into_iter().filter(|call| call.op == "stat").collect();
    assert!(!stats.is_empty() && stats.iter().all(|call| call.thread != main), "{stats:?}");
    assert_eq!(chooser.dir, "/music");
    // B closes immediately even while nearest is paused off-thread.
    let pause = bench.fake.lane_pause.clone();
    let held = pause.lock().unwrap();
    let mut cancelling = files::State::chooser(&bench.app, Layout::default(), "/music/missing/deep");
    let frame = Frame::new(&bench.app, &bench.view);
    assert!(matches!(cancelling.choose_input(&frame, &press(Key::B)), Chose::Closed));
    drop(held);
}
