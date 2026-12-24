use std::time::{Duration, Instant};

use server::config::Settings;
use server::music::player::Command;
use server::music::queue::Track;
use server::music::resume::{self, Resume, ResumeSource};
use ui::Label;
use ui::model::{Bottom, Key, Tab, Touch};
use ui::pace::Pace;

use super::read_ahead;
use super::ux::make_wav;
use crate::language;
use crate::nav::Flow;
use crate::nav::code::Code;
use crate::nav::code::tests::{pinned, serving};
use crate::nav::confirm::Ask;
use crate::nav::scan::Caller;
use crate::nav::setup::Setup;
use crate::nav::tests::on;
use crate::tests::{Bench, settled};
use crate::whole::FsExt;

const LONG_ONE: &str = "Midnight Signal Across the Eastern Harbor";
const LONG_TWO: &str = "Northern Lights Over the Quiet Shipyard";

fn setup_two_long_songs(bench: &mut Bench) {
    bench.app.sd.mkdirs("/3ds").unwrap();
    bench.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    bench.app.sd.mkdirs("/music").unwrap();
    bench
        .app
        .sd
        .write_all("/music/01.wav", &make_wav(40, LONG_ONE, "Northbound Tide", "Coastal Drive", Some(1)))
        .unwrap();
    bench
        .app
        .sd
        .write_all("/music/02.wav", &make_wav(40, LONG_TWO, "Northbound Tide", "Coastal Drive", Some(2)))
        .unwrap();
    read_ahead(bench);
    bench.tap(Touch::Tab(Tab::Music));
    bench.screens();
}

#[test]
fn track_change_and_reentering_plaque_reset_marquee_phase_to_zero() {
    let mut bench = on("music-marquee-reset", Tab::Home);
    setup_two_long_songs(&mut bench);

    // First overflowing song starts at zero.
    bench.press(Key::A);
    settled(&bench.app);
    bench.press(Key::B);
    let t0 = Instant::now();
    let flow = bench.screens_at(t0).1.flow.expect("first song marquee");
    assert!(flow.has_song && flow.has_marquee);
    assert_eq!(flow.marquee_steps, 0);

    let t4 = t0 + Duration::from_secs(4);
    let mid = bench.screens_at(t4).1.flow.expect("mid-scroll marquee");
    assert_eq!(mid.marquee_steps, 40);

    // Next overflowing track resets marquee to zero.
    bench.app.music.send(&bench.app, Command::Next);
    settled(&bench.app);
    let t45 = t0 + Duration::from_millis(4500);
    let next_song = bench.screens_at(t45).1.flow.expect("second song marquee");
    assert_eq!(next_song.marquee_steps, 0, "new track must start at offset zero");
    assert!(next_song.steps >= 45, "tab/equalizer flow keeps advancing");

    let hold_end = bench.screens_at(t45 + Duration::from_millis(2400)).1.flow.expect("still holding");
    assert_eq!(hold_end.marquee_steps, 24);
    let scroll_start = bench.screens_at(t45 + Duration::from_millis(2500)).1.flow.expect("starts scrolling");
    assert_eq!(scroll_start.marquee_steps, 25);

    // Leaving to Playing resets marquee phase.
    bench.press(Key::Y);
    bench.press(Key::B);
    let t8 = t0 + Duration::from_secs(8);
    let back_playing = bench.screens_at(t8).1.flow.expect("returned from Playing");
    assert_eq!(back_playing.marquee_steps, 0, "re-entering from Playing resets marquee");

    // Leaving to another tab and returning resets marquee phase.
    assert_eq!(bench.screens_at(t8 + Duration::from_secs(3)).1.flow.unwrap().marquee_steps, 30);
    bench.tap(Touch::Tab(Tab::Home));
    bench.tap(Touch::Tab(Tab::Music));
    let t12 = t0 + Duration::from_secs(12);
    let back_tab = bench.screens_at(t12).1.flow.expect("returned from Home");
    assert_eq!(back_tab.marquee_steps, 0, "re-entering Music tab resets marquee");

    // Darkening and relighting screens resets marquee phase.
    assert_eq!(bench.screens_at(t12 + Duration::from_secs(3)).1.flow.unwrap().marquee_steps, 30);
    bench.app.state.show_screens(false);
    bench.app.state.show_screens(true);
    bench.nav.relit(&bench.app);
    let t16 = t0 + Duration::from_secs(16);
    let relit = bench.screens_at(t16).1.flow.expect("relit marquee");
    assert_eq!(relit.marquee_steps, 0, "relighting screens resets marquee");

    bench.app.music.quit();

    // Switching saved resume to live playback resets marquee phase.
    let mut resumed = on("music-marquee-resume-live", Tab::Home);
    resumed.app.sd.mkdirs("/3ds").unwrap();
    resumed.app.sd.write_all("/3ds/dspfirm.cdc", &crate::tests::firmware()).unwrap();
    resumed.app.sd.mkdirs("/music").unwrap();
    resumed
        .app
        .sd
        .write_all("/music/01.wav", &make_wav(40, LONG_ONE, "Northbound Tide", "Coastal Drive", Some(1)))
        .unwrap();
    resume::save(
        resumed.app.sd.as_ref(),
        &Resume {
            track_path: "/music/01.wav".into(),
            title: LONG_ONE.into(),
            artist: "Northbound Tide".into(),
            elapsed_ms: 8_000,
            length_ms: Some(40_000),
            source: ResumeSource::Folder("/music".into()),
        },
    )
    .unwrap();
    read_ahead(&mut resumed);
    resumed.tap(Touch::Tab(Tab::Music));
    let start = Instant::now();
    assert_eq!(resumed.screens_at(start).1.flow.unwrap().marquee_steps, 0);
    assert_eq!(resumed.screens_at(start + Duration::from_secs(3)).1.flow.unwrap().marquee_steps, 30);

    // Start live playback without leaving Music list.
    let same = Track {
        path: "/music/01.wav".into(),
        title: LONG_ONE.into(),
        detail: "Northbound Tide · Coastal Drive".into(),
        millis: Some(40_000),
    };
    resumed.app.music.send(&resumed.app, Command::Play { tracks: vec![same].into(), first: 0, seed: 1, start_ms: 0 });
    settled(&resumed.app);
    let live = resumed.screens_at(start + Duration::from_secs(4)).1.flow.expect("live marquee");
    assert!(live.has_song && live.has_marquee);
    assert_eq!(live.marquee_steps, 0, "resume to live resets marquee");
    resumed.app.music.quit();
}

#[test]
fn shows_mini_player_gates_marquee_on_playing_page_and_modals() {
    let mut bench = on("music-marquee-modals", Tab::Home);
    setup_two_long_songs(&mut bench);

    // Pause an overflowing track on Music list.
    bench.press(Key::A);
    settled(&bench.app);
    bench.app.music.send(&bench.app, Command::Toggle);
    settled(&bench.app);
    bench.press(Key::B);

    let now = Instant::now();
    assert!(bench.nav.has_mini_marquee(&bench.app));
    assert_eq!(bench.nav.pace(&bench.app, &bench.view), Pace::Moving);
    assert_eq!(bench.screens_at(now).1.flow.unwrap().marquee_steps, 0);
    assert_eq!(bench.screens_at(now + Duration::from_secs(3)).1.flow.unwrap().marquee_steps, 30);

    // Page::Playing suppresses marquee and keeps pace still while paused.
    bench.press(Key::Y);
    assert!(!bench.nav.has_mini_marquee(&bench.app));
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { .. }));
    assert_eq!(bench.screens_at(now + Duration::from_secs(4)).1.flow, None);
    bench.press(Key::B);
    assert_eq!(bench.screens_at(now + Duration::from_secs(5)).1.flow.unwrap().marquee_steps, 0);

    // Options modal suppresses marquee and keeps pace still.
    bench.press(Key::X);
    assert!(!bench.nav.has_mini_marquee(&bench.app));
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { .. }));
    let (_, options_screen) = bench.screens_at(now + Duration::from_secs(6));
    assert!(matches!(options_screen.body, Bottom::Grid(_)));
    assert_eq!(options_screen.flow, None);
    bench.press(Key::B);
    assert_eq!(bench.screens_at(now + Duration::from_secs(7)).1.flow.unwrap().marquee_steps, 0);

    // Sort modal suppresses marquee and keeps pace still.
    bench.press(Key::Select);
    assert!(!bench.nav.has_mini_marquee(&bench.app));
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { .. }));
    assert_eq!(bench.screens_at(now + Duration::from_secs(8)).1.flow, None);
    bench.press(Key::B);
    assert_eq!(bench.screens_at(now + Duration::from_secs(9)).1.flow.unwrap().marquee_steps, 0);

    // PlaylistPicker modal suppresses marquee and keeps pace still.
    bench.press(Key::X);
    let Bottom::Grid(grid) = bench.screens_at(now + Duration::from_secs(10)).1.body else { panic!("not Song Options") };
    let add_idx = grid
        .cells
        .iter()
        .position(|cell| cell.label == language::string(Label::ActionAddToPlaylist))
        .expect("Add to playlist option");
    bench.tap(Touch::Row(add_idx));
    assert!(!bench.nav.has_mini_marquee(&bench.app));
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { .. }));
    let (_, picker_screen) = bench.screens_at(now + Duration::from_secs(11));
    assert!(matches!(picker_screen.body, Bottom::Menu(_)));
    assert_eq!(picker_screen.flow, None);
    bench.press(Key::B);
    assert!(bench.nav.has_mini_marquee(&bench.app));
    assert_eq!(bench.screens_at(now + Duration::from_secs(12)).1.flow.unwrap().marquee_steps, 0);

    // Opening Search keyboard suppresses marquee and resets phase.
    assert_eq!(bench.screens_at(now + Duration::from_secs(15)).1.flow.unwrap().marquee_steps, 30);
    assert!(matches!(bench.tap(Touch::Search), Flow::Type(_)));
    assert!(!bench.nav.has_mini_marquee(&bench.app));
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { .. }));
    bench.nav.typed(&bench.app, None);
    assert!(bench.nav.has_mini_marquee(&bench.app));
    assert_eq!(bench.screens_at(now + Duration::from_secs(16)).1.flow.unwrap().marquee_steps, 0);

    bench.app.music.quit();
}

#[test]
fn overlays_suppress_mini_marquee_and_keep_pace_still() {
    let (mut bench, url) = serving("music-marquee-overlays", &pinned());
    setup_two_long_songs(&mut bench);

    // Pause an overflowing track on Music list.
    bench.press(Key::A);
    settled(&bench.app);
    bench.app.music.send(&bench.app, Command::Toggle);
    settled(&bench.app);
    bench.press(Key::B);

    let now = Instant::now();
    let is_still = |bench: &mut Bench, after: u64| {
        let flow = bench.screens_at(now + Duration::from_secs(after)).1.flow;
        flow.is_none_or(|flow| !flow.has_marquee && flow.steps == 0)
    };
    assert!(bench.nav.has_mini_marquee(&bench.app));
    assert_eq!(bench.nav.pace(&bench.app, &bench.view), Pace::Moving);
    assert_eq!(bench.screens_at(now).1.flow.unwrap().marquee_steps, 0);
    assert_eq!(bench.screens_at(now + Duration::from_secs(3)).1.flow.unwrap().marquee_steps, 30);

    // Open prompt suppresses marquee, stays still, and resets phase.
    bench.nav.ask = Some(Ask::SignOutAll);
    assert!(!bench.nav.has_mini_marquee(&bench.app));
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { .. }));
    assert!(is_still(&mut bench, 4));
    bench.nav.ask = None;
    assert_eq!(bench.screens_at(now + Duration::from_secs(5)).1.flow.unwrap().marquee_steps, 0);

    // Open QR suppresses marquee, stays still, resets phase.
    let code = Code::open(&bench.app, &url, now + Duration::from_secs(6)).unwrap();
    bench.nav.qr = Some(code);
    assert!(!bench.nav.has_mini_marquee(&bench.app));
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { .. }));
    assert!(is_still(&mut bench, 6));
    bench.nav.qr = None;
    assert_eq!(bench.screens_at(now + Duration::from_secs(7)).1.flow.unwrap().marquee_steps, 0);

    // Release notes suppress marquee, stay still, and reset phase.
    bench.nav.updated("0.35.0", &bench.app.state.settings());
    assert!(!bench.nav.has_mini_marquee(&bench.app));
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { .. }));
    assert!(is_still(&mut bench, 8));
    bench.press(Key::B);
    assert_eq!(bench.screens_at(now + Duration::from_secs(9)).1.flow.unwrap().marquee_steps, 0);

    // Setup questions suppress marquee, stay still, and reset phase.
    bench.nav.setup = Setup::new(&Settings::default(), true);
    assert!(bench.nav.setup.is_asking());
    assert!(!bench.nav.has_mini_marquee(&bench.app));
    assert!(matches!(bench.nav.pace(&bench.app, &bench.view), Pace::Still { .. }));
    assert!(is_still(&mut bench, 10));
    bench.nav.setup = Setup::new(&Settings::default(), false);
    assert_eq!(bench.screens_at(now + Duration::from_secs(11)).1.flow.unwrap().marquee_steps, 0);

    // Camera scan overlay suppresses marquee and resets phase.
    bench.nav.open_scan(&bench.app, Caller::RemoteInstall);
    assert!(bench.nav.scan.is_open());
    assert!(!bench.nav.has_mini_marquee(&bench.app));
    assert!(is_still(&mut bench, 12));
    bench.press(Key::B);
    bench.nav.ask = None;
    assert!(bench.nav.has_mini_marquee(&bench.app));
    assert_eq!(bench.screens_at(now + Duration::from_secs(13)).1.flow.unwrap().marquee_steps, 0);

    bench.app.music.quit();
}
