mod sleep;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use server::lock::LockExt;
use server::music::player::{Command, Hold, Status, View};
use server::music::queue::{Repeat, Track};

use crate::tests::{Bench, WAIT, answered, firmware, wav};
use crate::whole::FsExt;

/// A card with sound firmware and three songs.
fn bench(name: &str) -> Bench {
    let bench = Bench::new(name, Some(&answered()));
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.mkdirs("/music").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &firmware()).unwrap();
    for song in ["a", "b", "c"] {
        bench.app.sd.write_all(&format!("/music/{song}.wav"), &wav()).unwrap();
    }
    bench
}

fn tracks() -> Arc<[Track]> {
    let track = |name: &str| Track {
        path: format!("/music/{name}.wav"),
        title: name.to_string(),
        detail: String::new(),
        millis: Some(1000),
    };
    Arc::new([track("a"), track("b"), track("c")])
}

/// The view once the sound thread took every command.
fn settled(bench: &Bench, is_lid_shut: bool, has_headphones: bool) -> View {
    let music = &bench.app.music;
    for _ in 0..2 {
        music.settle(WAIT);
        music.follow(&bench.app, is_lid_shut, has_headphones);
    }
    music.view()
}

#[test]
fn the_first_song_starts_the_sound_thread() {
    let bench = bench("music-start");
    assert_eq!(bench.app.music.view(), View::default());
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 1, seed: 1, start_ms: 0 });
    let view = settled(&bench, false, false);
    assert_eq!((view.status, view.now), (Status::Playing, Some(1)));
    assert!(view.keeps_awake());
    bench.app.music.send(&bench.app, Command::Toggle);
    assert!(!settled(&bench, false, false).keeps_awake());
    bench.app.music.quit();
    assert_eq!(bench.app.music.view(), View::default());
}

#[test]
fn without_headphones_a_closing_lid_pauses_and_opening_plays_on() {
    let bench = bench("music-lid");
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    assert_eq!(settled(&bench, false, false).status, Status::Playing);
    // Closing lid on speakers pauses; opening resumes.
    assert_eq!(settled(&bench, true, false).status, Status::Paused(Hold::Lid));
    assert_eq!(settled(&bench, false, false).status, Status::Playing);
    // Plugging in headphones, closing lid, then unplugging pauses Asked.
    assert_eq!(settled(&bench, false, true).status, Status::Playing);
    assert_eq!(settled(&bench, true, true).status, Status::Playing);
    assert_eq!(settled(&bench, true, false).status, Status::Paused(Hold::Asked));
    assert_eq!(settled(&bench, false, false).status, Status::Paused(Hold::Asked));
    bench.app.music.quit();
}

#[test]
fn initial_closed_lid_without_headphones_starts_paused_for_lid() {
    let bench = bench("music-init-lid");
    bench.fake.sound.is_lid_closed.store(true, Ordering::Relaxed);
    bench.fake.sound.has_headphones.store(false, Ordering::Relaxed);
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    assert_eq!(settled(&bench, true, false).status, Status::Paused(Hold::Lid));
    bench.app.music.quit();
}

#[test]
fn the_home_menu_pauses_at_the_same_place() {
    let bench = bench("music-home");
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 2, seed: 1, start_ms: 0 });
    let before = settled(&bench, false, true);
    bench.app.music.suspended();
    let after = settled(&bench, false, true);
    assert_eq!(after.status, Status::Paused(Hold::Asked));
    assert_eq!((after.now, after.elapsed), (before.now, before.elapsed));
    bench.app.music.quit();
}

#[test]
fn without_firmware_sound_is_refused_until_tried_again() {
    let bench = Bench::new("music-refused", Some(&answered()));
    bench.app.sd.mkdirs("/music").unwrap();
    bench.app.sd.write_all("/music/a.wav", &wav()).unwrap();
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    settled(&bench, false, true);
    let refusal = bench.app.music.refusal().expect("refused");
    assert_eq!(refusal.failure, server::failure::Failure::SoundFirmwareMissing);
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &firmware()).unwrap();
    assert!(bench.app.music.try_again(&bench.app));
    assert!(bench.app.music.refusal().is_none());
    assert_eq!(settled(&bench, false, true).status, Status::Playing);
    bench.app.music.quit();

    let empty = Bench::new("music-try-again-empty", Some(&answered()));
    assert!(!empty.app.music.try_again(&empty.app));
}

#[test]
fn a_song_that_fails_is_logged() {
    let bench = bench("music-logged");
    bench.app.sd.write_all("/music/a.wav", b"broken").unwrap();
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    assert_eq!(settled(&bench, false, true).now, Some(1));
    assert!(bench.logged().starts_with("PLAY /music/a.wav"), "{}", bench.logged());
    bench.app.music.quit();
}

#[test]
fn stop_drops_sound_output_and_play_reopens_lazily() {
    let bench = bench("music-lazy-dsp");
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    assert_eq!(settled(&bench, false, false).status, Status::Playing);
    assert_eq!(bench.fake.sound.opens.load(Ordering::Acquire), 1);
    assert_eq!(bench.fake.sound.live.load(Ordering::Acquire), 1);
    bench.app.music.send(&bench.app, Command::Stop);
    assert_eq!(settled(&bench, false, false).status, Status::Stopped);
    assert_eq!(bench.fake.sound.live.load(Ordering::Acquire), 0);
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 1, seed: 2, start_ms: 0 });
    assert_eq!(settled(&bench, false, false).status, Status::Playing);
    assert_eq!(bench.fake.sound.opens.load(Ordering::Acquire), 2);
    assert_eq!(bench.fake.sound.live.load(Ordering::Acquire), 1);
    bench.app.music.quit();
    assert_eq!(bench.fake.sound.live.load(Ordering::Acquire), 0);
}

#[test]
fn worker_panic_clears_link_and_recovers_on_next_play() {
    let bench = bench("music-panic-guard");
    bench.fake.sound.panic_once.store(true, Ordering::Release);
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    // Wait until EndGuard marks the link done after unwind.
    let deadline = Instant::now() + WAIT;
    while bench.app.music.is_running() {
        assert!(Instant::now() < deadline, "EndGuard did not mark panicked worker done");
        std::thread::sleep(Duration::from_millis(5));
    }
    bench.app.music.follow(&bench.app, false, false);
    assert_eq!(bench.app.music.view().status, Status::Stopped);
    // Sending Play again respawns a fresh worker instead of wedging.
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 2, seed: 3, start_ms: 0 });
    let view = settled(&bench, false, false);
    assert_eq!((view.status, view.now), (Status::Playing, Some(2)));
    bench.app.music.quit();
}

#[test]
fn shuffle_repeat_and_volume_sync_to_settings() {
    let bench = bench("music-prefs-sync");
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    bench.app.music.send(&bench.app, Command::Shuffle);
    bench.app.music.send(&bench.app, Command::Repeat);
    bench.app.music.send(&bench.app, Command::Volume(45));
    let view = settled(&bench, false, false);
    assert_eq!((view.shuffle, view.repeat, view.volume), (true, Repeat::Folder, 45));
    let settings = bench.app.state.settings();
    assert_eq!((settings.music_shuffle, settings.music_repeat, settings.music_volume), (true, Repeat::Folder, 45));
    bench.app.music.quit();
}

#[test]
fn follow_loop_surfaces_refusal_after_worker_exits() {
    let bench = Bench::new("music-refusal-loop", Some(&answered()));
    bench.app.sd.mkdirs("/music").unwrap();
    bench.app.sd.write_all("/music/a.wav", &wav()).unwrap();
    let active = bench.app.music.audio_active_flag();
    assert!(!active.load(Ordering::Acquire));
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    // Wait until refusal finishes worker before next frame.
    let deadline = Instant::now() + WAIT;
    while bench.app.music.is_running() {
        assert!(Instant::now() < deadline, "refused worker did not exit");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Loop contract checks `has_link()`, not `is_running()`.
    assert!(!bench.app.music.is_running());
    assert!(bench.app.music.has_link());
    if bench.app.music.has_link() {
        bench.app.music.follow(&bench.app, false, true);
    }
    assert!(!bench.app.music.has_link());
    let refusal = bench.app.music.refusal().expect("refusal surfaced");
    assert_eq!(refusal.failure, server::failure::Failure::SoundFirmwareMissing);
    assert!(!bench.app.music.view().keeps_awake());
    assert!(!active.load(Ordering::Acquire));
}

#[test]
fn follow_loop_clears_awake_and_audio_flag_on_unexpected_exit() {
    let bench = bench("music-exit-loop");
    let active = bench.app.music.audio_active_flag();
    assert!(!active.load(Ordering::Acquire));
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    assert!(active.load(Ordering::Acquire));
    let playing = settled(&bench, false, false);
    assert_eq!(playing.status, Status::Playing);
    assert!(playing.keeps_awake());
    assert!(active.load(Ordering::Acquire));
    // Simulate unexpected worker exit while playing.
    let link = bench.app.music.inner.locked().link.clone().unwrap();
    link.quit();
    assert!(link.wait_done(WAIT), "worker did not exit");
    assert!(!bench.app.music.is_running());
    assert!(bench.app.music.has_link());
    if bench.app.music.has_link() {
        bench.app.music.follow(&bench.app, false, false);
    }
    assert!(!bench.app.music.has_link());
    assert_eq!(bench.app.music.view().status, Status::Stopped);
    assert!(!bench.app.music.view().keeps_awake());
    assert!(!active.load(Ordering::Acquire));
    // Audio flag also tracks pause, resume, and stop transitions.
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 1, seed: 2, start_ms: 0 });
    assert!(settled(&bench, false, false).keeps_awake());
    assert!(active.load(Ordering::Acquire));
    bench.app.music.send(&bench.app, Command::Toggle);
    assert!(!settled(&bench, false, false).keeps_awake());
    assert!(!active.load(Ordering::Acquire));
    bench.app.music.send(&bench.app, Command::Toggle);
    assert!(settled(&bench, false, false).keeps_awake());
    assert!(active.load(Ordering::Acquire));
    bench.app.music.send(&bench.app, Command::Stop);
    assert!(!settled(&bench, false, false).keeps_awake());
    assert!(!active.load(Ordering::Acquire));
    bench.app.music.quit();
}

#[test]
fn all_unreadable_tracks_clear_audio_flag_after_settling() {
    let bench = bench("music-all-broken");
    for song in ["a", "b", "c"] {
        bench.app.sd.write_all(&format!("/music/{song}.wav"), b"broken").unwrap();
    }
    let active = bench.app.music.audio_active_flag();
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    assert!(active.load(Ordering::Acquire));
    let view = settled(&bench, false, false);
    assert_eq!(view.status, Status::Stopped);
    assert!(bench.app.music.refusal().is_none());
    assert!(bench.app.music.is_running());
    assert!(!active.load(Ordering::Acquire));
    bench.app.music.quit();
}

#[test]
fn try_again_preserves_atomic_start_ms() {
    let bench = Bench::new("music-try-again-start-ms", Some(&answered()));
    bench.app.sd.mkdirs("/music").unwrap();
    // Six-second WAV so 3000 ms start stays in range.
    let pcm = vec![0u8; 8000 * 6 * 2];
    let mut long_wav = Vec::with_capacity(44 + pcm.len());
    long_wav.extend_from_slice(b"RIFF");
    long_wav.extend_from_slice(&((36 + pcm.len()) as u32).to_le_bytes());
    long_wav.extend_from_slice(b"WAVEfmt ");
    long_wav.extend_from_slice(&16u32.to_le_bytes());
    long_wav.extend_from_slice(&1u16.to_le_bytes());
    long_wav.extend_from_slice(&1u16.to_le_bytes());
    long_wav.extend_from_slice(&8000u32.to_le_bytes());
    long_wav.extend_from_slice(&16000u32.to_le_bytes());
    long_wav.extend_from_slice(&2u16.to_le_bytes());
    long_wav.extend_from_slice(&16u16.to_le_bytes());
    long_wav.extend_from_slice(b"data");
    long_wav.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    long_wav.extend_from_slice(&pcm);
    bench.app.sd.write_all("/music/a.wav", &long_wav).unwrap();

    let list: Arc<[Track]> =
        Arc::new([Track { path: "/music/a.wav".into(), title: "a".into(), detail: String::new(), millis: None }]);
    bench.app.music.send(&bench.app, Command::Play { tracks: list, first: 0, seed: 1, start_ms: 3000 });
    settled(&bench, false, true);
    assert!(bench.app.music.refusal().is_some());

    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &firmware()).unwrap();
    bench.app.music.try_again(&bench.app);
    let view = settled(&bench, false, true);
    assert_eq!((view.status, view.now), (Status::Playing, Some(0)));
    assert!(view.elapsed >= 3000 && view.elapsed < 5000, "elapsed={}", view.elapsed);
    bench.app.music.quit();
}

/// Releases a gate on drop so panics never hang.
struct GateGuard(Arc<crate::tests::Gate>);

impl Drop for GateGuard {
    fn drop(&mut self) {
        self.0.release();
    }
}

#[test]
fn stop_fence_clears_live_view_at_once_and_blocks_stale_follow() {
    let bench = bench("music-stop-fence");
    let active = bench.app.music.audio_active_flag();
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 1, seed: 1, start_ms: 0 });
    bench.app.music.send(&bench.app, Command::Shuffle);
    bench.app.music.send(&bench.app, Command::Repeat);
    bench.app.music.send(&bench.app, Command::Volume(45));
    let playing = settled(&bench, false, false);
    assert_eq!((playing.status, playing.now), (Status::Playing, Some(1)));
    assert!(active.load(Ordering::Acquire));

    // Hold worker inside Output::clear so Stop stays unapplied.
    bench.fake.sound.clear_gate.close();
    let guard = GateGuard(bench.fake.sound.clear_gate.clone());
    bench.app.music.send(&bench.app, Command::Stop);

    // View is immediately stopped while preserving prefs.
    let stopped = bench.app.music.view();
    assert_eq!(stopped.status, Status::Stopped);
    assert!(!stopped.is_live() && !stopped.keeps_awake());
    assert_eq!((stopped.shuffle, stopped.repeat, stopped.volume), (true, Repeat::Folder, 45));
    assert!(!active.load(Ordering::Acquire));

    // Calling follow before worker applies Stop never resurrects Playing.
    for _ in 0..3 {
        bench.app.music.follow(&bench.app, false, false);
        let fenced = bench.app.music.view();
        assert_eq!(fenced.status, Status::Stopped);
        assert!(!fenced.is_live());
        assert!(!active.load(Ordering::Acquire));
    }

    drop(guard);
    let after = settled(&bench, false, false);
    assert_eq!(after.status, Status::Stopped);
    assert_eq!((after.shuffle, after.repeat, after.volume), (true, Repeat::Folder, 45));
    assert!(!active.load(Ordering::Acquire));
    bench.app.music.quit();
}

fn wait_gate_calls(gate: &crate::tests::Gate, target: usize) {
    let deadline = Instant::now() + WAIT;
    while gate.calls() < target {
        assert!(Instant::now() < deadline, "gate never reached {target} calls");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn play_after_unapplied_stop_keeps_fence_and_priming_across_transitions() {
    let bench = bench("music-stop-play-fence");
    let active = bench.app.music.audio_active_flag();
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    assert_eq!(settled(&bench, false, false).status, Status::Playing);

    let clears_before = bench.fake.sound.clear_gate.calls();
    let opens_before = bench.fake.sound.open_gate.calls();
    bench.fake.sound.clear_gate.close();
    bench.fake.sound.open_gate.close();
    let clear_guard = GateGuard(bench.fake.sound.clear_gate.clone());
    let open_guard = GateGuard(bench.fake.sound.open_gate.clone());

    // Stop enters Output::clear alone in its worker turn.
    bench.app.music.send(&bench.app, Command::Stop);
    wait_gate_calls(&bench.fake.sound.clear_gate, clears_before + 1);
    assert!(!bench.app.music.view().is_live());
    assert!(!active.load(Ordering::Acquire));

    // New Play queues behind Stop; follow ignores track 0.
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 2, seed: 2, start_ms: 0 });
    assert!(active.load(Ordering::Acquire));
    bench.app.music.follow(&bench.app, false, false);
    let while_stopping = bench.app.music.view();
    assert_eq!(while_stopping.status, Status::Stopped);
    assert!(while_stopping.now.is_none());
    assert!(active.load(Ordering::Acquire), "priming stays active while fenced");

    // Release Stop; Play blocks at open_gate after Stop publishes.
    drop(clear_guard);
    wait_gate_calls(&bench.fake.sound.open_gate, opens_before + 1);
    bench.app.music.follow(&bench.app, false, false);
    assert_eq!(bench.app.music.view().status, Status::Stopped);
    assert!(active.load(Ordering::Acquire), "priming survives Stop publish");

    // Release Play; worker settles onto track 2.
    drop(open_guard);
    let resumed = settled(&bench, false, false);
    assert_eq!((resumed.status, resumed.now), (Status::Playing, Some(2)));
    assert!(active.load(Ordering::Acquire));
    bench.app.music.quit();
}

#[test]
fn stop_fence_lifts_on_exact_applied_sequence_for_preceding_prefs() {
    let bench = bench("music-stop-exact-seq");
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    assert_eq!(settled(&bench, false, false).status, Status::Playing);

    bench.fake.sound.clear_gate.close();
    let guard = GateGuard(bench.fake.sound.clear_gate.clone());
    bench.app.music.send(&bench.app, Command::Shuffle);
    bench.app.music.send(&bench.app, Command::Repeat);
    bench.app.music.send(&bench.app, Command::Volume(45));
    bench.app.music.send(&bench.app, Command::Stop);
    assert_eq!(bench.app.music.view().volume, 100);

    // Once worker applies Stop, applied == stop_seq must un-fence.
    drop(guard);
    bench.app.music.settle(WAIT);
    bench.app.music.follow(&bench.app, false, false);
    let view = bench.app.music.view();
    assert_eq!(view.status, Status::Stopped);
    assert_eq!((view.shuffle, view.repeat, view.volume), (true, Repeat::Folder, 45));
    let settings = bench.app.state.settings();
    assert_eq!((settings.music_shuffle, settings.music_repeat, settings.music_volume), (true, Repeat::Folder, 45));
    bench.app.music.quit();
}

#[test]
fn pending_remap_survives_stale_follow_and_converges_without_double_apply() {
    let bench = bench("music-pending-remap");
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 1, start_ms: 0 });
    assert_eq!(settled(&bench, false, false).now, Some(0));

    // Hold worker in Output::clear so RemapPaths stays unapplied.
    let clears_before = bench.fake.sound.clear_gate.calls();
    bench.fake.sound.clear_gate.close();
    let guard = GateGuard(bench.fake.sound.clear_gate.clone());
    bench.app.music.send(&bench.app, Command::Next);
    wait_gate_calls(&bench.fake.sound.clear_gate, clears_before + 1);

    // Nesting prefix detects any double-apply after worker catches up.
    bench.app.music.send(&bench.app, Command::RemapPaths { from: "/music".into(), to: "/music/sub".into() });
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/sub/a.wav"));

    // Stale snapshots before remap_seq keep remapped paths.
    for _ in 0..3 {
        bench.app.music.follow(&bench.app, false, false);
        let view = bench.app.music.view();
        let queued: Vec<&str> = view.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
        assert_eq!(queued, ["/music/sub/a.wav", "/music/sub/b.wav", "/music/sub/c.wav"]);
        assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/sub/a.wav"));
    }

    // Release worker; converge cleanly without double-applying remap.
    drop(guard);
    bench.app.music.settle(WAIT);
    bench.app.music.follow(&bench.app, false, false);
    let after = bench.app.music.view();
    assert_eq!((after.status, after.now), (Status::Playing, Some(1)));
    let queued: Vec<&str> = after.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(queued, ["/music/sub/a.wav", "/music/sub/b.wav", "/music/sub/c.wav"]);
    assert!(bench.app.music.inner.locked().pending_remaps.is_empty());

    // Subsequent Play must not inherit old remaps.
    bench.app.music.send(&bench.app, Command::Play { tracks: tracks(), first: 0, seed: 2, start_ms: 0 });
    let next = settled(&bench, false, false);
    assert_eq!((next.status, next.now), (Status::Playing, Some(0)));
    assert_eq!(bench.app.music.live_path().as_deref(), Some("/music/a.wav"));
    bench.app.music.quit();
}
