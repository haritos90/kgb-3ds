//! Format line accuracy, song facts, and single-track panel stepping.

use std::sync::Arc;

use server::music::folder::{Listing, Song};
use server::music::library::LibrarySong;
use server::music::queue::Track;
use server::music::{Codec, Format};
use ui::Label;
use ui::model::{Bottom, Key};

use super::super::list::format_line;
use super::super::views::ViewRow;
use super::music;
use crate::language;
use crate::nav::{Frame, RowCursor};
use crate::tests::settled;

fn format_of(codec: Codec, rate: u32, channels: u8, kbps: u32) -> Format {
    Format { codec, rate, channels, kbps, frames: None }
}

#[test]
fn format_line_omits_zero_bitrate_trims_khz_and_shows_channels() {
    assert_eq!(format_line(&format_of(Codec::Mp3, 44_100, 2, 320)), "MP3 · 320 kb/s · 44.1 kHz · stereo");
    assert_eq!(format_line(&format_of(Codec::Ogg, 44_100, 2, 0)), "OGG · 44.1 kHz · stereo");
    assert_eq!(format_line(&format_of(Codec::Flac, 48_000, 2, 0)), "FLAC · 48 kHz · stereo");
    assert_eq!(format_line(&format_of(Codec::Flac, 96_000, 2, 1411)), "FLAC · 1411 kb/s · 96 kHz · stereo");
    assert_eq!(format_line(&format_of(Codec::Wav, 22_050, 1, 352)), "WAV · 352 kb/s · 22.05 kHz · mono");
    assert_eq!(format_line(&format_of(Codec::Wav, 11_025, 1, 0)), "WAV · 11.025 kHz · mono");
    assert_eq!(format_line(&format_of(Codec::Wav, 8_000, 1, 128)), "WAV · 128 kb/s · 8 kHz · mono");
}

#[test]
fn song_info_facts_omit_bitrate_when_zero_in_folders_and_views() {
    let mut bench = music("music-zero-kbps-facts", &["a.wav"]);
    let make_song = |name: &str, kbps: u32| Song {
        name: name.into(),
        size: 4096,
        modified: 0,
        codec: Codec::Ogg,
        track: Track {
            path: format!("/music/{name}"),
            title: name.into(),
            detail: String::new(),
            millis: Some(90_000),
        },
        artist: String::new(),
        album: String::new(),
        disc: None,
        number: None,
        format: Some(format_of(Codec::Ogg, 44_100, 2, kbps)),
    };
    let make_lib_song = |song: &Song| {
        Box::new(LibrarySong {
            name: song.name.clone(),
            size: song.size,
            track: song.track.clone(),
            artist: song.artist.clone(),
            album_artist: String::new(),
            album: song.album.clone(),
            disc: song.disc,
            number: song.number,
            format: song.format,
        })
    };
    let zero = make_song("zero.ogg", 0);
    let rated = make_song("rated.ogg", 192);
    bench.nav.music.listing =
        Some(Arc::new(Listing { songs: vec![zero.clone(), rated.clone()], ..Listing::default() }));
    bench.nav.music.rebuild_view();
    bench.nav.music.cursor = RowCursor::default();

    let bitrate_label = language::string(Label::FactBitRate);
    let frame = Frame::new(&bench.app, &bench.view);
    let Bottom::FilePanel(zero_panel) = bench.nav.music.panel(&frame) else { panic!("not FilePanel") };
    let zero_facts = &zero_panel.item.as_ref().expect("item").facts;
    assert!(!zero_facts.iter().any(|fact| fact.label == bitrate_label), "0 kb/s must omit bit rate: {zero_facts:?}");

    bench.press(Key::Down);
    let frame = Frame::new(&bench.app, &bench.view);
    let Bottom::FilePanel(rated_panel) = bench.nav.music.panel(&frame) else { panic!("not FilePanel") };
    let rated_facts = &rated_panel.item.as_ref().expect("item").facts;
    assert!(rated_facts.iter().any(|fact| fact.label == bitrate_label && fact.value == "192 kb/s"));

    // Library view Song rows also omit FactBitRate at 0 kb/s.
    bench.nav.music.view_rows = vec![
        ViewRow::Song { song: make_lib_song(&zero), is_missing: false },
        ViewRow::Song { song: make_lib_song(&rated), is_missing: false },
    ];
    bench.nav.music.cursor = RowCursor::default();
    let frame = Frame::new(&bench.app, &bench.view);
    let Bottom::FilePanel(view_zero) = bench.nav.music.view_panel(&frame) else { panic!("not FilePanel") };
    assert!(!view_zero.item.as_ref().expect("item").facts.iter().any(|fact| fact.label == bitrate_label));

    bench.nav.music.cursor.jump(1, 2, 10);
    let Bottom::FilePanel(view_rated) = bench.nav.music.view_panel(&frame) else { panic!("not FilePanel") };
    assert!(
        view_rated
            .item
            .as_ref()
            .expect("item")
            .facts
            .iter()
            .any(|fact| fact.label == bitrate_label && fact.value == "192 kb/s")
    );
}

#[test]
fn player_panel_can_step_tracks_single_vs_multi_song_queue() {
    let mut single = music("music-can-step-single", &["only.wav"]);
    single.press(Key::A);
    settled(&single.app);
    let Bottom::Player(single_panel) = single.screens().1.body else { panic!("not PlayerPanel") };
    assert!(!single_panel.can_step, "single-track queue disables stepping");
    single.app.music.quit();

    let mut multi = music("music-can-step-multi", &["a.wav", "b.wav"]);
    multi.press(Key::A);
    settled(&multi.app);
    let Bottom::Player(multi_panel) = multi.screens().1.body else { panic!("not PlayerPanel") };
    assert!(multi_panel.can_step, "multi-track queue enables stepping");
    multi.app.music.quit();
}
