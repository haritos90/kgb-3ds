//! Missing songs, told from the library until a check ends.

use std::sync::Arc;

use server::music::library::{self, LibrarySong};
use server::music::queue::Track;
use server::paths::COMPARED;
use server::state::{Job, JobEnd, Kind, Reach, Subject};
use ui::model::{Key, Touch};

use super::super::views::{LibraryFreshness, ViewRow};
use super::music;
use crate::tests::Bench;

const SONGS: usize = 1500;
/// Songs of the open list, and those the card lacks.
const LISTED: usize = 200;
const GONE: usize = 50;

fn path(at: usize) -> String {
    let name = ["Track", "Été d'or", "Песня ё"][at % 3];
    format!("/music/{name} {at}.wav")
}

fn song(at: usize) -> LibrarySong {
    let path = path(at);
    let track = Track { path: path.clone(), title: at.to_string(), detail: String::new(), millis: None };
    LibrarySong {
        name: path["/music/".len()..].to_string(),
        size: 0,
        track,
        artist: String::new(),
        album_artist: String::new(),
        album: String::new(),
        disc: None,
        number: None,
        format: None,
    }
}

/// Paths compared on this thread while `act` runs.
fn compared(act: impl FnOnce()) -> usize {
    COMPARED.set(0);
    act();
    COMPARED.get()
}

fn missing(bench: &Bench) -> usize {
    let is_missing = |row: &&ViewRow| matches!(row, ViewRow::Song { is_missing: true, .. });
    bench.nav.music.view_rows.iter().filter(is_missing).count()
}

#[test]
fn an_unchecked_playlist_is_held_against_the_library_in_few_steps() {
    let mut bench = music("music-playlist-unchecked", &["a.wav"]);
    let job = Job::new(Kind::Upload, Subject::Path("/other/x.bin".into()));
    bench.tap(Touch::Filter(3));
    bench.screens_at_rest();
    let lists = bench.nav.music.playlists.clone();
    let id = lists.create("Road", &[]).unwrap();
    // Every seventh song, some in capitals, then the lost ones.
    for at in (0..LISTED - GONE).map(|at| at * 7) {
        let listed = if at % 2 == 0 { path(at) } else { path(at).to_uppercase() };
        lists.add_track(&id, &listed).unwrap();
    }
    for at in SONGS..SONGS + GONE {
        lists.add_track(&id, &path(at)).unwrap();
    }
    bench.nav.music.library = Some(Arc::new(library::build((0..SONGS).map(song).collect(), false)));
    bench.nav.music.library_freshness = LibraryFreshness::Fresh;
    // Nothing is checked while a file is written.
    let writing = bench.app.state.begin(job, 1, Reach::Anywhere);
    bench.screens();
    bench.press(Key::Down);
    let opening = compared(|| {
        bench.press(Key::A);
    });
    assert_eq!((bench.nav.music.view_rows.len(), missing(&bench)), (LISTED, GONE));
    assert!(opening <= 4 * LISTED, "{opening} compared to open the list");

    let starred = compared(|| {
        lists.toggle_favorite("/music/a.wav").unwrap();
        bench.screens();
    });
    assert_eq!(missing(&bench), GONE);
    assert!(starred <= 4 * LISTED, "{starred} compared after a change elsewhere");
    writing.end(JobEnd::Done);
    bench.app.music.quit();
}

#[test]
fn a_change_of_another_list_keeps_what_was_checked() {
    let mut bench = music("music-playlist-kept-check", &["a.wav", "b.wav", "gone.wav"]);
    let lists = bench.nav.music.playlists.clone();
    let road = lists.create("Road", &[]).unwrap();
    for song in ["/music/a.wav", "/music/gone.wav"] {
        lists.add_track(&road, song).unwrap();
    }
    let gym = lists.create("Gym", &[]).unwrap();
    bench.screens();
    bench.app.sd.remove_file("/music/gone.wav").unwrap();
    bench.tap(Touch::Filter(3));
    bench.press(Key::Down);
    bench.press(Key::A);
    bench.screens_at_rest();
    let is_checked = |bench: &Bench| bench.nav.music.playlist_io.has_checked_playlist(&road, lists.stamp(&road));
    assert!(is_checked(&bench) && missing(&bench) == 1);

    // Other lists, a new name, another order, one song fewer.
    lists.toggle_favorite("/music/b.wav").unwrap();
    lists.add_track(&gym, "/music/b.wav").unwrap();
    lists.rename(&road, "Way", &[]).unwrap();
    lists.move_track(&road, 0, 1).unwrap();
    assert!(is_checked(&bench));
    lists.remove_track(&road, "/music/a.wav").unwrap();
    assert!(is_checked(&bench));
    // A song it had not, then a renamed file.
    lists.add_track(&road, "/music/b.wav").unwrap();
    assert!(!is_checked(&bench));
    bench.screens_at_rest();
    assert!(is_checked(&bench) && missing(&bench) == 1);
    lists.remap_prefix("/music/b.wav", "/music/c.wav");
    assert!(!is_checked(&bench));
    bench.app.music.quit();
}
