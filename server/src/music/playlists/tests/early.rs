//! Edits made before the saved playlists were read.

use super::*;
use crate::files::tripwire::{Act, Op, Snag};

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

#[test]
fn edits_wait_unsaved_until_a_save_takes_them() {
    let at = |op: Op<'_>| matches!(op, Op::Create(_)).then_some(Act::Fail);
    let fs = starred("playlists-unsaved", &["/music/a.mp3"]);
    let refused = Snag { inner: fs, state: state(), at: Box::new(at) };
    let store = Playlists::default();
    let waits = |store: &Playlists| [store.is_unsaved(false), store.is_unsaved(true)];
    store.remap_prefix("/other", "/moved");
    assert_eq!(waits(&store), [false; 2], "a moved folder is no edit");
    store.toggle_favorite("/music/b.mp3").unwrap();
    assert_eq!(waits(&store), [true, false]);
    assert!(store.flush(&refused, &refused.state).is_err());
    assert_eq!(waits(&store), [true; 2], "a save under way may fail as the last did");
    store.flush(&refused.inner, &refused.state).unwrap();
    assert_eq!(waits(&store), [false; 2]);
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
    let most = [
        (FILE_BYTES_MAX as usize, Refused::Create(PlaylistError::DuplicateName)),
        (size, Refused::Create(PlaylistError::TooLarge)),
    ];
    for ((most, refused), name) in most.into_iter().zip(["road", "A"]) {
        let store = Playlists::with_max_bytes(most);
        let early = store.create(name, &[]).unwrap();
        store.add_track(&early, "/y.mp3").unwrap();
        store.load(&fs, &state());
        assert_eq!((store.take_refused(), store.take_refused()), (Some(refused), None), "{name}");
        assert_eq!(store.snapshot(), saved.snapshot());
    }
}

#[test]
fn an_early_id_names_no_saved_list_and_nothing_once_loaded() {
    let fs = card("playlists-early-ids");
    let saved = Playlists::default();
    saved.load(&fs, &state());
    let gym = saved.create("Gym", &[]).unwrap();
    saved.add_track(&gym, "/x.mp3").unwrap();
    saved.flush(&fs, &state()).unwrap();

    let store = Playlists::default();
    let early = store.create("Road", &[]).unwrap();
    store.add_track(&early, "/y.mp3").unwrap();
    store.load(&fs, &state());
    let gone = Some(PlaylistError::NotFound);
    assert_eq!(store.rename(&early, "Zed", &[]).err(), gone);
    assert_eq!(store.add_track(&early, "/z.mp3").err(), gone);
    assert_eq!(store.toggle_track(&early, "/x.mp3").err(), gone);
    assert_eq!(store.remove_track(&early, "/x.mp3").err(), gone);
    assert_eq!(store.remove_track_at(&early, 0).err(), gone);
    assert_eq!(store.move_track(&early, 0, 0).err(), gone);
    assert_eq!(store.prune_missing(&early, |_| false), 0);
    assert_eq!(store.delete(&early).err(), gone);
    let lists = store.snapshot();
    assert_eq!(
        lists[1..].iter().map(|list| (list.name.as_str(), list.tracks.len())).collect::<Vec<_>>(),
        [("Gym", 1), ("Road", 1)]
    );
    assert_eq!((&lists[1].id, store.lasting_id(&early)), (&gym, Some(lists[2].id.clone())));
    // Nothing saved: the first list is exchanged too.
    let first = Playlists::default();
    let early = first.create("Road", &[]).unwrap();
    let empty = card("playlists-early-ids-empty");
    first.flush(&empty, &state()).unwrap();
    let again = Playlists::default();
    again.load(&empty, &state());
    assert_eq!(again.snapshot(), first.snapshot());
    assert_eq!(again.briefs().pop().map(|list| list.id), first.lasting_id(&early));
}

#[test]
fn a_refused_or_unchanged_early_edit_leaves_valid_playlists_clean() {
    let fs = card("playlists-early-clean");
    let saved = Playlists::default();
    saved.load(&fs, &state());
    saved.toggle_favorite("/a.mp3").unwrap();
    for at in 1..PLAYLISTS_MAX {
        saved.create(&format!("List {at}"), &[]).unwrap();
    }
    saved.flush(&fs, &state()).unwrap();

    // Refused early create leaves the valid saved file clean.
    let refused = Playlists::default();
    refused.create("Road", &[]).unwrap();
    refused.load(&fs, &state());
    assert_eq!(refused.take_refused(), Some(Refused::Create(PlaylistError::TooManyPlaylists)));
    assert!(!refused.is_dirty() && !refused.needs_flush());

    // Early edit that already matches disk stays clean too.
    let noop = Playlists::default();
    noop.toggle_favorite("/a.mp3").unwrap();
    noop.load(&fs, &state());
    assert_eq!(noop.take_refused(), None);
    assert!(!noop.is_dirty() && !noop.needs_flush());
}
