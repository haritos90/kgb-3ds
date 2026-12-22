//! A playlists file that a stopped save set aside.

use super::*;
use crate::config::Settings;
use crate::files::tripwire::{Act, Op, Snag};
use crate::state::State;

const SONG: &str = "/music/a.mp3";
const OTHER: &str = "/music/b.mp3";

/// A card whose playlists file holds `song` as a favorite.
fn starred(name: &str, song: &str) -> HostFs {
    let fs = card(name);
    let store = Playlists::default();
    store.toggle_favorite(song).unwrap();
    store.flush(&fs).unwrap();
    fs
}

fn loaded(fs: &dyn Fs) -> Playlists {
    let store = Playlists::default();
    store.load(fs);
    store
}

#[test]
fn a_save_stopped_between_its_renames_loses_no_playlists() {
    let fs = starred("playlists-stopped-save", SONG);
    fs.rename(PLAYLISTS_FILE, &card::aside_path(PLAYLISTS_FILE)).unwrap();

    let store = loaded(&fs);
    assert!(store.is_loaded() && store.is_favorite(SONG));
    store.toggle_favorite(OTHER).unwrap();
    store.flush(&fs).unwrap();
    let again = loaded(&fs);
    assert!(again.is_favorite(SONG) && again.is_favorite(OTHER));
}

#[test]
fn a_file_that_cannot_be_put_back_is_a_failed_load() {
    let fs = starred("playlists-stuck-aside", SONG);
    fs.rename(PLAYLISTS_FILE, &card::aside_path(PLAYLISTS_FILE)).unwrap();

    let is_stuck = |op: Op<'_>| matches!(op, Op::Rename(_, PLAYLISTS_FILE)).then_some(Act::Fail);
    let stuck = Snag { inner: fs, state: State::new(Settings::default()), at: Box::new(is_stuck) };
    let store = Playlists::default();
    store.toggle_favorite(OTHER).unwrap();
    assert!(!store.flush(&stuck).unwrap() && !store.is_loaded(), "nothing is written over a file not read");

    store.flush(&stuck.inner).unwrap();
    let again = loaded(&stuck.inner);
    assert!(again.is_favorite(SONG) && again.is_favorite(OTHER));
}
