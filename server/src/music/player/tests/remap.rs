//! Unit tests for live queue path remapping in `Player`.

use std::sync::Arc;

use super::{Bench, RATE, level_song};
use crate::music::player::{Command, Status};
use crate::music::queue::Track;
use crate::music::tests::{card, put};
use crate::platform::Fs;

#[test]
fn remap_paths_updates_live_view_and_opens_subsequent_tracks_at_new_path() {
    let fs = card("player-remap-live");
    put(&fs, "/music/AlbumA/01.wav", &level_song(100, 6, RATE));
    put(&fs, "/music/AlbumA/02.wav", &level_song(200, 6, RATE));
    let tracks: Arc<[Track]> = Arc::new([
        Track { path: "/music/AlbumA/01.wav".into(), title: "First".into(), detail: "Band".into(), millis: None },
        Track { path: "/music/AlbumA/02.wav".into(), title: "Second".into(), detail: "Band".into(), millis: None },
    ]);
    let mut bench = Bench { fs, out: crate::music::tests::Fake::default(), player: super::Player::new(), tracks };

    // RemapPaths while stopped is a safe no-op.
    bench.send(Command::RemapPaths { from: "/music/AlbumA".into(), to: "/music/Renamed".into() });
    assert_eq!(bench.view().status, Status::Stopped);

    bench.play(0);
    assert_eq!(bench.view().now, Some(0));
    bench.send(Command::Toggle);
    assert!(matches!(bench.view().status, Status::Paused(_)));

    // Rename parent folder on card and notify live player.
    bench.fs.rename("/music/AlbumA", "/music/Renamed").unwrap();
    bench.send(Command::RemapPaths { from: "/music/albuma".into(), to: "/music/Renamed".into() });

    let view = bench.view();
    let paths: Vec<&str> = view.tracks.as_ref().unwrap().iter().map(|track| track.path.as_str()).collect();
    assert_eq!(paths, ["/music/Renamed/01.wav", "/music/Renamed/02.wav"]);
    assert_eq!(view.now, Some(0));

    // Next opens track 1 at its remapped path without failure.
    bench.send(Command::Toggle);
    bench.send(Command::Next);
    assert_eq!(bench.view().status, Status::Playing);
    assert_eq!(bench.view().now, Some(1));
    let current = &bench.view().tracks.unwrap()[1].path;
    assert_eq!(current, "/music/Renamed/02.wav");
    assert!(bench.player.take_events().is_empty(), "remapped track opened cleanly");
}
