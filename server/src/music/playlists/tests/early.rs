//! Edits made before the saved playlists were read.

use super::*;

/// A card with `saved` in Favorites.
fn starred(name: &str, saved: &[&str]) -> HostFs {
    let fs = card(name);
    let store = Playlists::default();
    for path in saved {
        store.toggle_favorite(path).unwrap();
    }
    store.flush(&fs, &state()).unwrap();
    fs
}

fn favorites(store: &Playlists) -> Vec<String> {
    store.playlist(FAVORITES_ID).unwrap().tracks
}

#[test]
fn a_song_moved_before_the_load_moves_alone() {
    let fs = starred("playlists-early-move", &["/x.mp3", "/y.mp3", "/z.mp3"]);
    // From, to, and what stands after the saved songs.
    let moves = [
        (2, 1, ["/a.mp3", "/c.mp3", "/b.mp3"]),
        (0, 1, ["/b.mp3", "/a.mp3", "/c.mp3"]),
        (0, 2, ["/b.mp3", "/c.mp3", "/a.mp3"]),
    ];
    for (from, to, added) in moves {
        let store = Playlists::default();
        for path in ["/a.mp3", "/b.mp3", "/c.mp3"] {
            store.toggle_favorite(path).unwrap();
        }
        assert_eq!(store.move_track(FAVORITES_ID, from, to), Ok(true));
        assert_eq!(favorites(&store), added);
        store.load(&fs, &state());
        assert_eq!(favorites(&store), [&["/x.mp3", "/y.mp3", "/z.mp3"][..], &added[..]].concat(), "{from} to {to}");
    }
}

#[test]
fn a_move_beside_a_song_already_saved_ends_beside_it() {
    let fs = starred("playlists-early-move-kept", &["/x.mp3", "/b.mp3", "/y.mp3"]);
    let store = Playlists::default();
    for path in ["/a.mp3", "/B.MP3", "/c.mp3"] {
        store.toggle_favorite(path).unwrap();
    }
    assert_eq!(store.move_track(FAVORITES_ID, 2, 1), Ok(true));
    store.load(&fs, &state());
    assert_eq!(favorites(&store), ["/x.mp3", "/c.mp3", "/b.mp3", "/y.mp3", "/a.mp3"]);
}

#[test]
fn an_early_edit_the_saved_lists_leave_no_room_for_is_told() {
    let fs = card("playlists-early-refused");
    let saved = Playlists::default();
    let road = saved.create("Road", &[]).unwrap();
    saved.add_track(&road, "/x.mp3").unwrap();
    saved.flush(&fs, &state()).unwrap();
    let size = format::encoded_bytes(&saved.snapshot());
    let most = [(FILE_BYTES_MAX as usize, PlaylistError::DuplicateName), (size, PlaylistError::TooLarge)];
    for ((most, refused), name) in most.into_iter().zip(["road", "A"]) {
        let store = Playlists::with_max_bytes(most);
        let early = store.create(name, &[]).unwrap();
        store.add_track(&early, "/y.mp3").unwrap();
        store.load(&fs, &state());
        assert_eq!((store.take_refused(), store.take_refused()), (Some(refused), None), "{name}");
        assert_eq!(store.snapshot(), saved.snapshot());
    }
}
