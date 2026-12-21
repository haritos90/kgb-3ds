//! Partial redraw checks on Playing and PlayerPanel.

use std::sync::Arc;

use ui::Canvas;
use ui::model::{Bottom, BottomScreen, Flowing, Held, Key, PlayerPanel, Playing, Queued, Repeat, Top, TopScreen};
use ui::picture::Picture;
use ui::screens::{COVER_SIZE, draw_bottom, draw_top, redraw_bottom, redraw_top};

use super::support::{bottom, packed, pixels, sample, sample_top, top};
use super::{bottom_in_parts, top_in_parts};

#[expect(clippy::panic, reason = "test helper fails the test")]
fn with_playing(screen: &TopScreen, change: impl FnOnce(&mut Playing)) -> TopScreen {
    let mut next = screen.clone();
    let Top::Playing(playing) = &mut next.body else { panic!("not Playing") };
    change(playing);
    next
}

#[expect(clippy::panic, reason = "test helper fails the test")]
fn with_player(screen: &BottomScreen, change: impl FnOnce(&mut PlayerPanel)) -> BottomScreen {
    let mut next = screen.clone();
    let Bottom::Player(player) = &mut next.body else { panic!("not PlayerPanel") };
    change(player);
    next
}

fn cover_art(rgb: u32) -> Arc<Picture> {
    let side = COVER_SIZE as usize;
    Arc::new(Picture::from_pixels(side, side, vec![packed(rgb); side * side]).unwrap())
}

#[test]
fn now_playing_top_draws_state_time_and_facts_in_parts() {
    let mut shown = with_playing(&sample_top("music-playing"), |playing| {
        playing.title = "Übergang: Étoile & Äther Across the Harbor".into();
        playing.detail = "Gypsy Quartet · Midnight Quay".into();
        playing.is_favorite = true;
        playing.cover = Some(cover_art(0xD83820));
    });
    let mut canvas = top(&shown);
    let full_written = top(&shown).written();
    let cover_before = pixels(&canvas, (19, 31, COVER_SIZE + 2, COVER_SIZE + 2));
    let steps: [fn(&mut Playing); 19] = [
        |playing| playing.elapsed = "0:05".into(),
        |playing| playing.elapsed = "0:06".into(),
        |playing| playing.elapsed = "1:02:30".into(),
        |playing| playing.length = "1:45:10".into(),
        |playing| playing.permille = 999,
        |playing| playing.elapsed = "0:00".into(),
        |playing| playing.length = "3:18".into(),
        |playing| playing.permille = 0,
        |playing| (playing.cover, playing.elapsed) = (Some(cover_art(0xD83820)), "2:48".into()),
        |playing| playing.is_paused = true,
        |playing| playing.is_paused = false,
        |playing| playing.volume = 50,
        |playing| playing.volume = 0,
        |playing| playing.volume = 5,
        |playing| playing.shuffle = true,
        |playing| playing.shuffle = false,
        |playing| playing.repeat = Repeat::Song,
        |playing| playing.repeat = Repeat::Off,
        |playing| playing.repeat = Repeat::Folder,
    ];
    for change in steps {
        let next = with_playing(&shown, change);
        let before = canvas.written();
        assert!(top_in_parts(&shown, &next) && redraw_top(&mut canvas, &shown, &next));
        assert!((canvas.written() - before) * 5 < full_written && canvas.pixels() == top(&next).pixels());
        assert_eq!(pixels(&canvas, (19, 31, COVER_SIZE + 2, COVER_SIZE + 2)), cover_before);
        shown = next;
    }
    let display = with_playing(&sample_top("music-playing"), |playing| playing.title = "Übergang Ů".into());
    assert!(top_in_parts(&display, &with_playing(&display, |playing| playing.is_paused = true)));
    assert!(top_in_parts(&sample_top("music-playing"), &sample_top("music-paused")));
    assert!(top_in_parts(&sample_top("music-paused"), &sample_top("music-playing")));
}

#[test]
fn playing_screens_fall_back_on_structural_changes() {
    let base = with_playing(&sample_top("music-playing"), |playing| playing.cover = Some(cover_art(0xD83820)));
    for next in [
        with_playing(&base, |playing| playing.title = "Another Track".into()),
        with_playing(&base, |playing| playing.detail = "New Artist · New Album".into()),
        with_playing(&base, |playing| playing.format = "FLAC · 960 kb/s".into()),
        with_playing(&base, |playing| playing.is_favorite = true),
        with_playing(&base, |playing| playing.cover = None),
        with_playing(&base, |playing| playing.cover = Some(cover_art(0x2080D8))),
        with_playing(&base, |playing| playing.next = vec![Queued { name: "Fresh".into(), length: "4:12".into() }]),
        sample_top("music-list"),
    ] {
        let mut canvas = top(&base);
        assert!(!top_in_parts(&base, &next) && !redraw_top(&mut canvas, &base, &next));
        draw_top(&mut canvas, &next);
        assert_eq!(canvas.pixels(), top(&next).pixels());
    }
    let panel = sample("music-playing");
    let prompted = BottomScreen { prompt: sample("home-stop-ask").prompt, ..panel.clone() };
    for next in [
        with_player(&panel, |player| player.position = "4 of 12".into()),
        with_player(&panel, |player| player.can_step = false),
        sample("music-options"),
        sample("music-list"),
        prompted.clone(),
    ] {
        let mut canvas = bottom(&panel);
        assert!(!bottom_in_parts(&panel, &next) && !redraw_bottom(&mut canvas, &panel, &next));
        draw_bottom(&mut canvas, &next);
        assert_eq!(canvas.pixels(), bottom(&next).pixels());
    }
    assert!(!bottom_in_parts(&prompted, &panel));
}

#[track_caller]
fn step_panel(canvas: &mut Canvas, shown: &BottomScreen, next: BottomScreen, limit: u64) -> BottomScreen {
    let before = canvas.written();
    assert!(bottom_in_parts(shown, &next) && redraw_bottom(canvas, shown, &next));
    assert!(canvas.written() - before < limit && canvas.pixels() == bottom(&next).pixels());
    next
}

#[test]
fn player_panel_draws_cards_and_toggles_in_parts() {
    type PanelStep = (fn(&mut PlayerPanel), u64);
    let mut shown = sample("music-playing");
    let (mut canvas, full) = (bottom(&shown), bottom(&shown).written());
    let steps: [PanelStep; 23] = [
        (|player| player.permille = 120, 4),
        (|player| player.permille = 125, 4),
        (|player| player.permille = 999, 4),
        (|player| player.elapsed = "1:02:30".into(), 4),
        (|player| player.length = "1:45:10".into(), 4),
        (|player| player.permille = 0, 4),
        (|player| player.elapsed = "0:00".into(), 4),
        (|player| player.length = "3:18".into(), 4),
        (|player| player.seeking = Some(0), 4),
        (|player| player.seeking = Some(1000), 4),
        (|player| player.seeking = Some(500), 4),
        (|player| player.seeking = None, 4),
        (|player| player.volume = 50, 6),
        (|player| player.volume = 0, 6),
        (|player| player.volume = 5, 6),
        (|player| player.lid_keys = false, 4),
        (|player| player.lid_keys = true, 4),
        (|player| player.shuffle = true, 10),
        (|player| player.shuffle = false, 10),
        (|player| player.repeat = Repeat::Song, 10),
        (|player| player.repeat = Repeat::Off, 10),
        (|player| player.is_paused = true, 10),
        (|player| player.is_paused = false, 10),
    ];
    for (change, factor) in steps {
        shown = step_panel(&mut canvas, &shown, with_player(&shown, change), full / factor);
    }
    let held_on =
        BottomScreen { held: Some(Held::Key(Key::A)), ..with_player(&shown, |player| player.is_paused = true) };
    shown = step_panel(&mut canvas, &shown, held_on, full / 4);
    shown = step_panel(&mut canvas, &shown, with_player(&shown, |player| player.is_paused = false), full / 10);
    let released = BottomScreen {
        held: None,
        flow: Some(Flowing::song(7)),
        ..with_player(&shown, |player| (player.permille, player.elapsed) = (410, "1:21".into()))
    };
    step_panel(&mut canvas, &shown, released, full / 3);
    for target in ["music-playing-lid-off", "music-paused"] {
        assert!(bottom_in_parts(&sample("music-playing"), &sample(target)));
    }
    // Single-track partial redraw keeps dimmed Prev and Next exact.
    let single = with_player(&sample("music-playing"), |player| {
        player.position = "1 of 1".into();
        player.can_step = false;
    });
    let mut single_canvas = bottom(&single);
    let single_next = with_player(&single, |player| {
        player.permille = 750;
        player.elapsed = "2:28".into();
        player.is_paused = true;
    });
    step_panel(&mut single_canvas, &single, single_next, full / 3);
}
