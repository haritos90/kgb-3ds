use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use server::config::Folder;
use server::lock::LockExt;
use server::music::cache::Cached;
use server::music::library::{self, ScanPhase};
use server::music::tags::Tags;
use server::music::{Codec, Format};
use server::platform::{Entry, FileRead, FileWrite, Fs, Space};
use ui::Label;
use ui::model::{Bottom, Key, Tab, Touch};

use super::super::Page;
use super::live_library::{make_song, seeded_music};
use super::names;
use super::ux::make_wav;
use crate::language;
use crate::tests::{Bench, answered, card, wait_until};
use crate::whole::FsExt;

/// Card wrapper gating one directory list and one file open.
struct GateFs {
    inner: Arc<dyn Fs>,
    list_path: String,
    open_path: String,
    list_gate: Arc<Mutex<()>>,
    open_gate: Arc<Mutex<()>>,
    reached_list: Arc<AtomicBool>,
    reached_open: Arc<AtomicBool>,
}

impl GateFs {
    fn on(name: &str, list_path: &str, open_path: &str) -> Arc<GateFs> {
        Arc::new(GateFs {
            inner: card(name),
            list_path: list_path.into(),
            open_path: open_path.into(),
            list_gate: Arc::default(),
            open_gate: Arc::default(),
            reached_list: Arc::new(AtomicBool::new(false)),
            reached_open: Arc::new(AtomicBool::new(false)),
        })
    }
}

impl Fs for GateFs {
    fn stat(&self, path: &str) -> io::Result<Entry> {
        self.inner.stat(path)
    }
    fn list(&self, path: &str, each: &mut dyn FnMut(Entry) -> bool) -> io::Result<()> {
        if path == self.list_path {
            self.reached_list.store(true, Ordering::Release);
            let _hold = self.list_gate.locked();
        }
        self.inner.list(path, each)
    }
    fn open(&self, path: &str) -> io::Result<Box<dyn FileRead>> {
        if path == self.open_path {
            self.reached_open.store(true, Ordering::Release);
            let _hold = self.open_gate.locked();
        }
        self.inner.open(path)
    }
    fn create(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.create(path, size)
    }
    fn append(&self, path: &str, size: Option<u64>) -> io::Result<Box<dyn FileWrite>> {
        self.inner.append(path, size)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.inner.mkdir(path)
    }
    fn remove_file(&self, path: &str) -> io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &str) -> io::Result<()> {
        self.inner.remove_dir(path)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.inner.rename(from, to)
    }
    fn space(&self) -> io::Result<Space> {
        self.inner.space()
    }
}

fn wait_for(flag: &AtomicBool, label: &str) {
    wait_until(|| flag.load(Ordering::Acquire), &format!("timed out waiting for {label}"));
}

/// Draws until the library scan is taken.
pub(super) fn finish_scan(bench: &mut Bench) {
    wait_until(
        || {
            bench.screens();
            bench.nav.music.library_scan.is_none()
        },
        "the scan never ended",
    );
    bench.fake.lanes_apart.store(false, Ordering::Relaxed);
}

#[test]
fn cancelled_scan_and_non_list_or_other_root_stop_is_moving() {
    let mut bench =
        seeded_music("music-cancel-no-spin", &[("Sub/a.wav", make_wav(1, "Alpha", "Ada", "Dawn", Some(1)))]);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let guard = bench.fake.lane_pause.hold();

    bench.tap(Touch::Filter(1));
    bench.screens();
    let progress = bench.nav.music.library_scan.as_ref().expect("active scan").progress.clone();
    progress.set_total(1);
    progress.set_indexed(1);
    progress.set_phase(ScanPhase::Reading);
    progress
        .publish_snapshot(Arc::new(library::build(vec![make_song("/music/Sub/a.wav", "Alpha", "Ada", "Dawn")], false)));
    assert!(bench.nav.music.is_moving(), "active scan snapshot wakes next frame");

    // Non-list page and mismatched root do not report moving.
    bench.nav.music.page = Page::Playing;
    assert!(!bench.nav.music.is_moving(), "Playing page skips list snapshot wake");
    bench.nav.music.page = Page::List;
    assert!(bench.nav.music.is_moving());

    bench.nav.music.root = "/other".into();
    assert!(!bench.nav.music.is_moving(), "other root scan skips wake");
    bench.nav.music.root = "/music".into();
    assert!(bench.nav.music.is_moving());

    // Cancelling the scan stops is_moving even with unseen snapshot.
    bench.nav.music.mark_library_stale();
    assert!(bench.nav.music.library_scan.is_some());
    assert!(!bench.nav.music.is_moving(), "cancelled scan must not spin 60fps");

    drop(guard);
    finish_scan(&mut bench);
}

#[test]
fn changing_music_root_mid_scan_cancels_active_scan() {
    let mut bench =
        seeded_music("music-root-change-cancels-scan", &[("Sub/a.wav", make_wav(1, "Alpha", "Ada", "Dawn", Some(1)))]);
    bench.app.sd.mkdirs("/tunes").unwrap();
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let guard = bench.fake.lane_pause.hold();

    bench.tap(Touch::Filter(1));
    bench.screens();
    let old_cancel = bench.nav.music.library_scan.as_ref().expect("active scan").cancel.clone();
    assert!(!old_cancel.load(Ordering::Relaxed));

    // Changing music_folder triggers reset_root and cancels active scan immediately.
    bench.app.update_settings(|settings| settings.music_folder = Folder::parse("/tunes").unwrap());
    bench.screens();
    assert_eq!(bench.nav.music.root, "/tunes");
    assert!(old_cancel.load(Ordering::Relaxed), "reset_root cancelled active library scan");

    drop(guard);
    finish_scan(&mut bench);
}

#[test]
fn library_scan_progress_wakes_ui_before_job_ends() {
    let gate = GateFs::on("music-scan-wakes-ui", "/music/Sub", "/music/Sub/a.wav");
    gate.mkdirs("/3ds/kgb").unwrap();
    answered().save(gate.as_ref(), server::time::Formats::default()).unwrap();
    gate.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    gate.mkdirs("/music/Sub").unwrap();
    gate.write_all("/music/Sub/a.wav", &make_wav(1, "Alpha", "Ada", "Dawn", Some(1))).unwrap();

    let mut bench = Bench::on(gate.clone());
    bench.nav.tick(&bench.app, true);
    bench.nav.tick(&bench.app, true);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);

    let list_guard = gate.list_gate.locked();
    let open_guard = gate.open_gate.locked();
    bench.tap(Touch::Tab(Tab::Music));
    bench.tap(Touch::Filter(1));
    bench.screens();
    wait_for(&gate.reached_list, "Phase 1 list");

    // Clear wakeup flag; let Phase 1 finish while open blocks.
    bench.app.signals.take_finished();
    drop(list_guard);
    wait_for(&gate.reached_open, "Phase 2 open");

    assert!(!bench.nav.music.library_lane.has_result(), "scan job still blocked in Phase 2");
    assert!(bench.app.signals.take_finished(), "on_progress signaled UI wakeup mid-scan");

    drop(open_guard);
    finish_scan(&mut bench);
}

#[test]
fn empty_scanning_artists_and_albums_open_options_with_music_folder() {
    let mut bench =
        seeded_music("music-empty-scan-options", &[("Sub/a.wav", make_wav(1, "Alpha", "Ada", "Dawn", Some(1)))]);
    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let guard = bench.fake.lane_pause.hold();

    // Check both empty scanning Artists and empty scanning Albums.
    for chip in [1usize, 2usize] {
        bench.tap(Touch::Filter(chip));
        bench.screens();
        assert!(bench.nav.music.view_rows.is_empty());

        bench.press(Key::X);
        let Bottom::Grid(grid) = bench.screens().1.body else { panic!("expected Options grid") };
        assert_eq!(grid.title, language::string(Label::HeadOptions));
        assert_eq!(grid.cells[grid.cursor].label, language::string(Label::SettingMusicFolder));
        assert_eq!(grid.cells[grid.cursor].value, "/music");

        bench.press(Key::A);
        assert!(bench.nav.music.chooser.is_some(), "chip {chip} opened folder chooser");
        bench.press(Key::Select);
        assert!(bench.nav.music.chooser.is_none());
    }

    drop(guard);
    finish_scan(&mut bench);
}

#[test]
fn cached_songs_show_before_the_card_is_read_and_stay_provisional() {
    let gate = GateFs::on("music-cache-first", "/music", "");
    gate.mkdirs("/3ds/kgb").unwrap();
    answered().save(gate.as_ref(), server::time::Formats::default()).unwrap();
    gate.mkdirs("/music/Sub").unwrap();
    gate.write_all("/music/Sub/a.wav", &make_wav(1, "Alpha", "Ada", "Dawn", Some(1))).unwrap();
    let mut bench = Bench::on(gate.clone());
    bench.nav.tick(&bench.app, true);
    bench.nav.tick(&bench.app, true);
    let format = Format { codec: Codec::Wav, rate: 8_000, channels: 1, kbps: 128, frames: Some(8_000) };
    let tags = Tags { artist: "Cached Band".into(), ..Tags::default() };
    bench.nav.music.songs.put("/music/Sub/a.wav".into(), 100, 0, Cached::Song { tags, format });
    bench.tap(Touch::Tab(Tab::Music));

    bench.fake.lanes_apart.store(true, Ordering::Relaxed);
    let guard = gate.list_gate.locked();
    bench.tap(Touch::Filter(1));
    wait_until(|| !names(&mut bench).is_empty(), "the cached songs never showed");
    assert_eq!(names(&mut bench), ["Cached Band"]);
    assert!(bench.nav.music.library_freshness.is_stale(), "a scan still has to end");

    drop(guard);
    finish_scan(&mut bench);
    assert_eq!(names(&mut bench), ["Ada"]);
    assert!(!bench.nav.music.library_freshness.is_stale());
}
